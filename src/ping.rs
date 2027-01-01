use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use iroh::endpoint::Connection;
use tokio::task::JoinSet;

use crate::{
    config::Settings,
    network::{self, PING_ALPN},
    slot::{self, Protocol, Serve},
    target::{self, Destination},
};

async fn echo(conn: Connection, timeout: Duration) -> Result<()> {
    let (mut send, mut recv) = tokio::time::timeout(timeout, conn.accept_bi()).await??;
    tokio::io::copy(&mut recv, &mut send).await?;
    send.finish()?;
    send.stopped().await?;
    Ok(())
}

pub async fn serve(settings: &Settings, max_connections: u64, serve: Serve<'_>) -> Result<()> {
    let (ep, server) =
        slot::bind_server(settings, vec![PING_ALPN.to_vec()], Protocol::Ping, serve).await?;
    slot::announce(
        settings,
        &ep,
        server.as_deref(),
        "ping connect",
        " --count 3",
    )?;
    let mut tasks = JoinSet::new();
    // Handshakes of strangers and open sessions have separate budgets.
    let (pending, active) = (network::Pending::default(), network::Counter::default());
    loop {
        tokio::select! {
            incoming = ep.accept() => {
                let incoming = incoming.context("endpoint closed")?;
                // A full budget retries unvalidated sources and evicts the oldest
                // handshake that has not sent its hello.
                let Some((incoming, mut handshaking)) = pending.screen(incoming) else {
                    continue;
                };
                let timeout = settings.timeout;
                let server = server.clone();
                let active = active.clone();
                tasks.spawn(async move {
                    let Some(conn) = slot::accept(server.as_deref(), incoming, "ping", &mut handshaking).await else {
                        return Ok(());
                    };
                    drop(handshaking);
                    let full = network::at_capacity(active.get(), max_connections);
                    let Some(_serving) = (!full).then(|| active.try_take(max_connections)).flatten() else {
                        conn.close(network::BUSY.into(), b"the server is at its connection limit");
                        return Ok(());
                    };
                    crate::stats::track(&conn);
                    echo(conn, timeout).await
                });
            }
            Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                if !matches!(result, Ok(Ok(()))) { note!("ping client disconnected or failed"); }
            }
        }
    }
}

pub async fn connect(
    settings: &Settings,
    target: &str,
    addrs: &[String],
    count: u64,
    interval: f64,
    as_json: bool,
) -> Result<()> {
    let destination = Destination::parse(target, addrs).await?;
    let ep = target::bind_client(settings, &destination.target).await?;
    let result = async {
        let conn = target::connect(
            &ep,
            &destination,
            PING_ALPN,
            Protocol::Ping,
            "ping connect",
            settings,
        )
        .await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        for seq in 1..=count {
            let payload = seq.to_be_bytes();
            let started = Instant::now();
            let mut reply = [0; 8];
            tokio::time::timeout(settings.timeout, async {
                send.write_all(&payload).await?;
                recv.read_exact(&mut reply).await?;
                Ok::<_, anyhow::Error>(())
            })
            .await
            .context("ping timed out")??;
            ensure!(reply == payload, "invalid ping reply");
            let mut info = network::path_info(&conn);
            info["seq"] = seq.into();
            info["rtt_ms"] = (started.elapsed().as_secs_f64() * 1000.0).into();
            if as_json {
                out!("{info}");
            } else {
                out!(
                    "seq={seq} rtt={:.3}ms QUIC route={} carrier={} remote={}",
                    info["rtt_ms"].as_f64().unwrap(),
                    info["route"].as_str().unwrap(),
                    info["carrier"].as_str().unwrap(),
                    info["remote_addr"].as_str().unwrap_or("unknown")
                );
            }
            if seq < count {
                tokio::time::sleep(Duration::from_secs_f64(interval)).await;
            }
        }
        send.finish()?;
        tokio::time::timeout(settings.timeout, recv.read_to_end(4096)).await??;
        Ok(())
    }
    .await;
    ep.close().await;
    result
}

/// Runs a paired-machines-only ping server (`--peers-only`) for the desktop app,
/// stopping cooperatively when `settings.ui.stopped()` triggers.
pub(crate) async fn serve_app(settings: &Settings) -> Result<()> {
    settings.ui.check_stopped()?;
    settings.ui.step(crate::app::Step::Registering);
    let serve = Serve {
        slot: Some(""),
        allow: &[],
        port: None,
        peers_only: true,
    };
    let (ep, server) =
        slot::bind_server(settings, vec![PING_ALPN.to_vec()], Protocol::Ping, serve).await?;
    if settings.ui.is_stopped() {
        ep.close().await;
        return Err(crate::ui::Stopped.into());
    }
    settings.ui.step(crate::app::Step::WaitingForPeer);
    let mut tasks = JoinSet::new();
    let (pending, active) = (network::Pending::default(), network::Counter::default());
    let max_connections = 64u64;
    loop {
        tokio::select! {
            () = settings.ui.stopped() => break,
            incoming = ep.accept() => {
                let Some(incoming) = incoming else { break; };
                let Some((incoming, mut handshaking)) = pending.screen(incoming) else {
                    continue;
                };
                let timeout = settings.timeout;
                let server = server.clone();
                let active = active.clone();
                tasks.spawn(async move {
                    let Some(conn) = slot::accept(server.as_deref(), incoming, "ping", &mut handshaking).await else {
                        return Ok(());
                    };
                    drop(handshaking);
                    let full = network::at_capacity(active.get(), max_connections);
                    let Some(_serving) = (!full).then(|| active.try_take(max_connections)).flatten() else {
                        conn.close(network::BUSY.into(), b"the server is at its connection limit");
                        return Ok(());
                    };
                    echo(conn, timeout).await
                });
            }
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }
    tasks.abort_all();
    ep.close().await;
    Ok(())
}

/// Pings a paired machine (`peer:NAME`) for the desktop app, emitting structured
/// samples as they arrive and respecting cooperative stop.
pub(crate) async fn connect_app(
    settings: &Settings,
    peer: &str,
    count: u64,
) -> Result<Vec<crate::app::PingSample>> {
    settings.ui.check_stopped()?;
    crate::identity::check_slot_name(peer)?;
    let count = count.clamp(1, 20);
    let target = format!("peer:{peer}");
    let destination = Destination::parse(&target, &[]).await?;
    let remote =
        destination
            .target
            .remote("ping connect", Protocol::Ping, &destination.addrs, settings)?;
    settings.ui.step(crate::app::Step::Registering);
    let ep = target::bind_client(settings, &destination.target).await?;
    if settings.ui.is_stopped() {
        ep.close().await;
        return Err(crate::ui::Stopped.into());
    }
    let result = async {
        settings.ui.step(crate::app::Step::Connecting);
        let conn = tokio::select! {
            res = slot::connect(&ep, &remote, Protocol::Ping, settings) => res?,
            () = settings.ui.stopped() => return Err(crate::ui::Stopped.into()),
        };
        settings.ui.step(crate::app::Step::Transferring);
        let (mut send, mut recv) = tokio::select! {
            res = conn.open_bi() => res?,
            () = settings.ui.stopped() => return Err(crate::ui::Stopped.into()),
        };
        let mut samples = Vec::with_capacity(count as usize);
        for seq in 1..=count {
            let payload = seq.to_be_bytes();
            let started = Instant::now();
            let mut reply = [0; 8];
            let exchange = tokio::time::timeout(settings.timeout, async {
                send.write_all(&payload).await?;
                recv.read_exact(&mut reply).await?;
                Ok::<_, anyhow::Error>(())
            });
            tokio::select! {
                res = exchange => res.context("ping timed out")??,
                () = settings.ui.stopped() => return Err(crate::ui::Stopped.into()),
            }
            ensure!(reply == payload, "invalid ping reply");
            let rtt_ms = started.elapsed().as_secs_f64() * 1000.0;
            let (route, carrier) = network::path_route_and_carrier(&conn);
            let sample = crate::app::PingSample {
                seq,
                rtt_ms,
                route,
                carrier,
            };
            settings
                .ui
                .diagnostic(crate::app::DiagnosticEvent::PingSample(sample.clone()));
            samples.push(sample);
            if seq < count {
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_millis(400)) => {}
                    () = settings.ui.stopped() => return Err(crate::ui::Stopped.into()),
                }
            }
        }
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_secs(2), recv.read_to_end(4096)).await;
        Ok(samples)
    }
    .await;
    ep.close().await;
    result
}
