//! Diagnostics & Benchmarks tab: relay check, paired-machine ping, and throughput benchmark.

use iroh_toolbox::app::{self, BenchDirection, RelayInfo, Step};
use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, Callout, ControlSize, Dialog, Divider, Kit,
    Progress, Select, Switch,
};

use crate::GuiApp;
use crate::errors::step_label;
use crate::state::{
    BenchRunState, DiagServerStatus, Diagnostic, Modal, PingRunState, RelayCheckState,
    bench_direction_label, format_ping_summary,
};
use crate::text as copy;
use crate::view::switch_kit;

const PING_COUNTS: [u64; 3] = [3, 5, 10];
const BENCH_SIZES: [u64; 3] = [4 * 1024 * 1024, 16 * 1024 * 1024, 64 * 1024 * 1024];

fn local_name(app: &GuiApp) -> &str {
    app.state
        .machine
        .as_ref()
        .map_or(copy::THIS_MACHINE, |m| m.name.as_str())
}

pub fn reminder(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(Modal::DiagReminder { test, peer, .. }) = &app.state.modal else {
        return;
    };
    let name = match test {
        Diagnostic::Ping => copy::DIAG_PING_START,
        Diagnostic::Bench => copy::DIAG_BENCH_START,
    };
    Dialog::new("diag-reminder", copy::reminder_title(name, peer))
        .open(true)
        .fit()
        .width(430.0)
        .body_padded(true)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| {
            let fx = app.state.close_modal();
            app.dispatch(fx, tx);
        })
        .child(
            text(copy::reminder_body(name, peer, local_name(app)))
                .font(k.ty.ui)
                .color(k.c.text_base)
                .wrap(),
        )
        .footer(
            row()
                .gap(8.0)
                .child(
                    Button::new(copy::CANCEL)
                        .variant(ButtonVariant::Neutral)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let fx = app.state.close_modal();
                            app.dispatch(fx, tx);
                        })
                        .build(k)
                        .key("diag-cancel"),
                )
                .child(
                    Button::new(copy::run_test(name))
                        .variant(ButtonVariant::Contrast)
                        .disabled(!app.state.diagnostic_target_is_current())
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let fx = app.state.confirm_diagnostic();
                            app.dispatch(fx, tx);
                        })
                        .build(k)
                        .key("diag-confirm"),
                ),
        )
        .build(k, layer);
}

fn test_row(k: &Kit, compact: bool, local: El, client: El) -> El {
    row()
        .w_full()
        .center_y()
        .gap(if compact { 8.0 } else { 18.0 })
        .child(col().w(if compact { 136.0 } else { 208.0 }).child(local))
        .child(el().w(1.0).h_frac(1.0).fill(k.c.border_base))
        .child(col().grow(1.0).shrink().min_w(0.0).child(client))
}

pub fn results(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(Modal::DiagResults { test }) = app.state.modal else {
        return;
    };
    let (title, lines) = match test {
        Diagnostic::Ping => {
            let (peer, samples) = match &app.state.diagnostics.ping_run {
                PingRunState::Done { peer, samples } => (peer, samples),
                _ => return,
            };
            let lines = format_ping_summary(peer, samples)
                .into_iter()
                .chain(samples.iter().map(|sample| {
                    copy::diag_ping_sample_line(
                        sample.seq,
                        sample.rtt_ms,
                        &sample.route,
                        &sample.carrier,
                    )
                }))
                .collect::<Vec<_>>();
            (copy::DIAG_PING_RESULTS, lines)
        }
        Diagnostic::Bench => {
            let BenchRunState::Done { peer, results } = &app.state.diagnostics.bench_run else {
                return;
            };
            let lines = std::iter::once(peer.clone())
                .chain(results.iter().map(|result| {
                    copy::diag_bench_result_line(
                        bench_direction_label(result.direction),
                        result.mbps,
                        &app::format_size(result.bytes),
                        result.seconds,
                        &result.route,
                        &result.carrier,
                    )
                }))
                .collect();
            (copy::DIAG_BENCH_RESULTS, lines)
        }
    };
    let close = |app: &mut GuiApp, tx: &mut Tx| {
        let effects = app.state.close_modal();
        app.dispatch(effects, tx);
    };
    let mut body = col().w_full().gap(4.0);
    for line in lines {
        body = body.child(text(line).font(k.ty.mono).color(k.c.text_base).wrap());
    }
    Dialog::new("diag-results", title)
        .open(true)
        .fit()
        .width(520.0)
        .on_close_tx(close)
        .child(body)
        .footer(
            Button::new(copy::DIAG_DETAILS_DONE)
                .variant(ButtonVariant::Neutral)
                .press_on_return(true)
                .on_press(close)
                .build(k)
                .autofocus()
                .key("diag-results-done"),
        )
        .build(k, layer);
}

fn readout(k: &Kit, test: Diagnostic, hint: &str, summary: Option<String>) -> El {
    let Some(summary) = summary else {
        return text(hint).font(k.ty.caption()).color(k.c.text_muted).wrap();
    };
    let (key, label) = match test {
        Diagnostic::Ping => ("diag-ping-results", copy::DIAG_PING_RESULTS),
        Diagnostic::Bench => ("diag-bench-results", copy::DIAG_BENCH_RESULTS),
    };
    row()
        .w_full()
        .gap(4.0)
        .center_y()
        .role("status")
        .child(
            text(summary)
                .font(k.ty.caption())
                .color(crate::view::accent(k))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .wrap(),
        )
        .child(
            Button::new(copy::DIAG_DETAILS)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .press_on_return(true)
                .on_press(move |app: &mut GuiApp| app.state.open_diagnostic_results(test))
                .build(k)
                .label(label)
                .key(key),
        )
}

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>, compact: bool) -> El {
    let mut panel = col()
        .key("diagnostics-panel")
        .role("tabpanel")
        .label(copy::TAB_DIAGNOSTICS)
        .w_full()
        .gap(if compact { 8.0 } else { 14.0 });
    if app.state.peers.is_empty() && !app.state.diagnostics.has_any_live_job() {
        return panel
            .child(relay_section(app, k))
            .child(peer_target_section(app, k, layer));
    }
    let local = col()
        .gap(4.0)
        .w_full()
        .child(
            text(copy::diag_server(local_name(app)))
                .font(k.ty.ui_medium)
                .color(k.c.text_strong)
                .truncate(),
        )
        .child(
            text(copy::DIAG_SERVER_HINT)
                .font(k.ty.caption())
                .color(k.c.text_muted)
                .wrap(),
        );
    let grid = col()
        .w_full()
        .radius(k.radius.lg)
        .border(1.0, k.c.border_muted)
        .border_layout()
        .fill(k.c.layer_01)
        .px(if compact { 8.0 } else { 16.0 })
        .py(if compact { 8.0 } else { 14.0 })
        .gap(if compact { 8.0 } else { 14.0 })
        .child(test_row(
            k,
            compact,
            local,
            peer_target_section(app, k, layer),
        ))
        .child(Divider::horizontal().build(k))
        .child(ping_section(app, k, layer, compact))
        .child(Divider::horizontal().build(k))
        .child(bench_section(app, k, layer, compact));
    panel = panel.child(grid);
    panel.child(relay_section(app, k))
}

fn relay_section(app: &GuiApp, k: &Kit) -> El {
    let c = &k.c;
    let direct_only = app
        .state
        .machine
        .as_ref()
        .is_some_and(|m| m.relay == RelayInfo::DirectOnly);
    let (running, stopping) = match &app.state.diagnostics.relay {
        RelayCheckState::Running { stopping, .. } => (true, *stopping),
        _ => (false, false),
    };

    let action_btn = if running {
        Button::new(copy::STOP)
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Regular)
            .disabled(stopping)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.stop_relay_check();
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("diag-relay-stop")
    } else {
        Button::new(copy::DIAG_RELAY_CHECK_BUTTON)
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Regular)
            .disabled(direct_only || app.state.quitting)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.start_relay_check();
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("diag-relay-check")
    };

    let mut section = col()
        .key("diag-relay-section")
        .role("region")
        .label(copy::DIAG_RELAY_HEADING)
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(copy::DIAG_RELAY_HEADING)
                                .font(k.ty.ui_medium)
                                .color(c.text_strong),
                        )
                        .child(
                            text(if direct_only {
                                copy::DIAG_RELAY_DIRECT_ONLY_NOTE
                            } else {
                                copy::DIAG_RELAY_DESCRIPTION
                            })
                            .font(k.ty.caption())
                            .color(c.text_muted)
                            .wrap(),
                        ),
                )
                .child(action_btn),
        );

    match &app.state.diagnostics.relay {
        RelayCheckState::Idle => {}
        RelayCheckState::Running { .. } => {
            section = section.child(
                Progress::new(None)
                    .label(copy::DIAG_RELAY_CHECKING)
                    .build(k)
                    .key("diag-relay-progress"),
            );
        }
        RelayCheckState::Done(res) => {
            section = section.child(
                row()
                    .key("diag-relay-result")
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(8.0)
                    .center_y()
                    .radius(k.radius.md)
                    .fill(c.layer_01)
                    .border(1.0, c.border_muted)
                    .border_layout()
                    .child(
                        Badge::new(copy::DIAG_RELAY_ONLINE)
                            .variant(BadgeVariant::Success)
                            .build(k),
                    )
                    .child(
                        text(copy::diag_relay_summary(
                            &res.relay,
                            res.registration_ms,
                            res.custom,
                        ))
                        .font(k.ty.ui)
                        .color(c.text_base)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                    ),
            );
        }
        RelayCheckState::Error {
            notice,
            details_expanded,
        } => {
            section = section.child(diag_error_callout(
                "diag-relay-error",
                notice,
                *details_expanded,
                |app| app.state.toggle_relay_details(),
                |app, tx| {
                    let fx = app.state.copy_relay_details();
                    app.dispatch(fx, tx);
                },
                k,
            ));
        }
    }

    section
}

fn peer_target_section(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) -> El {
    let c = &k.c;
    if app.state.peers.is_empty() {
        return row()
            .key("diag-no-peers")
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(12.0)
            .center_y()
            .radius(k.radius.md)
            .fill(c.layer_01)
            .border(1.0, c.border_muted)
            .border_layout()
            .child(
                text(copy::DIAG_TARGET_NO_PEERS)
                    .font(k.ty.ui)
                    .color(c.text_muted)
                    .wrap()
                    .grow(1.0)
                    .shrink(),
            )
            .child(
                Button::new(copy::PAIR_BUTTON)
                    .variant(ButtonVariant::Neutral)
                    .disabled(app.state.has_active_pairing() || app.state.quitting)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let fx = app.state.open_pair_modal();
                        app.dispatch(fx, tx);
                    })
                    .build(k)
                    .key("diag-pair-button"),
            );
    }

    let names: Vec<_> = app.state.peers.iter().map(|p| p.name.as_str()).collect();
    col()
        .key("diag-target-section")
        .w_full()
        .gap(6.0)
        .child(
            text(copy::DIAG_CLIENT)
                .font(k.ty.ui_medium)
                .color(c.text_strong),
        )
        .child(
            Select::new("diag-peer", &names)
                .label(copy::DIAG_TARGET_LABEL)
                .current(app.state.diagnostics.selected_peer.as_deref())
                .fill()
                .open_state(&app.inputs.diag_peer, |app: &mut GuiApp| {
                    &mut app.inputs.diag_peer
                })
                .on_choose(|app: &mut GuiApp, name, _| app.state.select_diag_peer(name.into()))
                .build(k, layer),
        )
}

fn ping_section(app: &GuiApp, k: &Kit, layer: &mut Vec<El>, compact: bool) -> El {
    let c = &k.c;
    let no_peers = app.state.peers.is_empty();
    let server = &app.state.diagnostics.ping_server;
    let switch_on = server.is_switch_on();
    let switch_disabled = app.state.quitting || server.is_stopping() || (!switch_on && no_peers);

    let server_status = match server {
        DiagServerStatus::Off => {
            if no_peers {
                copy::INBOX_NO_PEERS
            } else {
                copy::INBOX_OFF
            }
        }
        DiagServerStatus::Starting { .. } => copy::INBOX_STARTING,
        DiagServerStatus::Waiting { .. } | DiagServerStatus::Busy { .. } => {
            copy::DIAG_PING_SERVE_WAITING
        }
        DiagServerStatus::Stopping { .. } => copy::INBOX_STOPPING,
        DiagServerStatus::Error { notice, .. } => notice.message.as_str(),
    };

    let server_row = row()
        .key("diag-ping-server-row")
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(copy::DIAG_PING_SERVE_LABEL)
                        .font(k.ty.ui)
                        .color(c.text_base),
                )
                .child(
                    text(server_status)
                        .key("diag-ping-server-status")
                        .wrap()
                        .font(k.ty.caption())
                        .color(c.text_muted),
                ),
        )
        .child(
            Switch::new(switch_on)
                .standard()
                .key("diag-ping-server-switch")
                .label(copy::DIAG_PING_SERVE_LABEL)
                .hide_label()
                .disabled(switch_disabled)
                .on_toggle_tx(|app: &mut GuiApp, tx: &mut Tx| {
                    let fx = app.state.toggle_ping_server();
                    app.dispatch(fx, tx);
                })
                .build(&switch_kit(k)),
        );

    let (ping_running, ping_stopping) = match &app.state.diagnostics.ping_run {
        PingRunState::Running { stopping, .. } => (true, *stopping),
        _ => (false, false),
    };
    let count_idx = PING_COUNTS
        .iter()
        .position(|&c| c == app.state.diagnostics.ping_count)
        .unwrap_or(1);
    let labels = PING_COUNTS.map(|n| format!("{n} pings"));
    let count_picker = Select::new("diag-ping-count", &labels)
        .label(copy::DIAG_PING_COUNT_LABEL)
        .current(Some(&labels[count_idx]))
        .disabled(ping_running || app.state.quitting)
        .width(106.0)
        .open_state(&app.inputs.ping_count, |app: &mut GuiApp| {
            &mut app.inputs.ping_count
        })
        .on_choose(move |app: &mut GuiApp, value, _| {
            if let Some(i) = labels.iter().position(|v| v == value) {
                app.state.set_ping_count(PING_COUNTS[i]);
            }
        })
        .build(k, layer);
    let ping_btn = if ping_running {
        Button::new(copy::STOP)
            .variant(ButtonVariant::Neutral)
            .disabled(ping_stopping)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.stop_ping();
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("diag-ping-stop")
    } else {
        Button::new(copy::DIAG_PING_START)
            .variant(ButtonVariant::Contrast)
            .disabled(
                no_peers || app.state.diagnostics.selected_peer.is_none() || app.state.quitting,
            )
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.request_diagnostic(Diagnostic::Ping);
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("diag-ping-start")
    };

    let controls = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .flex_wrap()
        .child(count_picker)
        .child(spacer())
        .child(ping_btn);

    let mut section = col()
        .key("diag-ping-section")
        .role("region")
        .label(copy::DIAG_PING_HEADING)
        .w_full()
        .gap(6.0);
    let summary = match &app.state.diagnostics.ping_run {
        PingRunState::Done { peer, samples } => samples.last().map(|sample| {
            copy::diag_ping_readout(
                peer,
                samples.len(),
                samples.iter().map(|sample| sample.rtt_ms).sum::<f64>() / samples.len() as f64,
                &sample.route,
            )
        }),
        _ => None,
    };
    let client = col().w_full().gap(4.0).child(controls).child(readout(
        k,
        Diagnostic::Ping,
        copy::DIAG_PING_HINT,
        summary,
    ));
    section = section.child(test_row(k, compact, server_row, client));

    if let DiagServerStatus::Error {
        notice,
        details_expanded,
    } = server
    {
        section = section.child(diag_error_callout(
            "diag-ping-server-error",
            notice,
            *details_expanded,
            |app| app.state.toggle_ping_server_details(),
            |app, tx| {
                let fx = app.state.copy_ping_server_details();
                app.dispatch(fx, tx);
            },
            k,
        ));
    }

    match &app.state.diagnostics.ping_run {
        PingRunState::Idle => {}
        PingRunState::Running {
            peer,
            step,
            samples,
            stopping,
            ..
        } => {
            let status = if *stopping {
                copy::STOPPING.to_owned()
            } else if *step == Step::Transferring {
                copy::diag_ping_running(peer, copy::DIAG_STEP_PINGING)
            } else {
                copy::diag_ping_running(peer, &step_label(*step, Some(peer), false))
            };
            section = section.child(
                Progress::new(None)
                    .label(status)
                    .build(k)
                    .key("diag-ping-progress"),
            );
            if let Some(sample) = samples.last() {
                section = section.child(
                    text(copy::diag_ping_sample_line(
                        sample.seq,
                        sample.rtt_ms,
                        &sample.route,
                        &sample.carrier,
                    ))
                    .font(k.ty.mono)
                    .color(c.text_muted)
                    .wrap(),
                );
            }
        }
        PingRunState::Done { .. } => {}
        PingRunState::Error {
            notice,
            details_expanded,
            ..
        } => {
            section = section.child(diag_error_callout(
                "diag-ping-run-error",
                notice,
                *details_expanded,
                |app| app.state.toggle_ping_run_details(),
                |app, tx| {
                    let fx = app.state.copy_ping_run_details();
                    app.dispatch(fx, tx);
                },
                k,
            ));
        }
    }

    section
}

fn bench_section(app: &GuiApp, k: &Kit, layer: &mut Vec<El>, compact: bool) -> El {
    let c = &k.c;
    let no_peers = app.state.peers.is_empty();
    let server = &app.state.diagnostics.bench_server;
    let switch_on = server.is_switch_on();
    let switch_disabled = app.state.quitting || server.is_stopping() || (!switch_on && no_peers);

    let server_status = match server {
        DiagServerStatus::Off => {
            if no_peers {
                copy::INBOX_NO_PEERS
            } else {
                copy::INBOX_OFF
            }
        }
        DiagServerStatus::Starting { .. } => copy::INBOX_STARTING,
        DiagServerStatus::Waiting { .. } => copy::DIAG_BENCH_SERVE_WAITING,
        DiagServerStatus::Busy { .. } => copy::DIAG_BENCH_SERVE_BUSY,
        DiagServerStatus::Stopping { .. } => copy::INBOX_STOPPING,
        DiagServerStatus::Error { notice, .. } => notice.message.as_str(),
    };

    let server_row = row()
        .key("diag-bench-server-row")
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(copy::DIAG_BENCH_SERVE_LABEL)
                        .font(k.ty.ui)
                        .color(c.text_base),
                )
                .child(
                    text(server_status)
                        .key("diag-bench-server-status")
                        .wrap()
                        .font(k.ty.caption())
                        .color(c.text_muted),
                ),
        )
        .child(
            Switch::new(switch_on)
                .standard()
                .key("diag-bench-server-switch")
                .label(copy::DIAG_BENCH_SERVE_LABEL)
                .hide_label()
                .disabled(switch_disabled)
                .on_toggle_tx(|app: &mut GuiApp, tx: &mut Tx| {
                    let fx = app.state.toggle_bench_server();
                    app.dispatch(fx, tx);
                })
                .build(&switch_kit(k)),
        );

    let (bench_running, bench_stopping) = match &app.state.diagnostics.bench_run {
        BenchRunState::Running { stopping, .. } => (true, *stopping),
        _ => (false, false),
    };
    let directions = [
        BenchDirection::Upload,
        BenchDirection::Download,
        BenchDirection::Both,
    ];
    let dir_picker = Select::new(
        "diag-bench-direction",
        &directions.map(bench_direction_label),
    )
    .label(copy::DIAG_BENCH_DIRECTION_LABEL)
    .current(Some(bench_direction_label(
        app.state.diagnostics.bench_direction,
    )))
    .disabled(bench_running || app.state.quitting)
    .width(if compact { 104.0 } else { 120.0 })
    .open_state(&app.inputs.bench_direction, |app: &mut GuiApp| {
        &mut app.inputs.bench_direction
    })
    .on_choose(move |app: &mut GuiApp, value, _| {
        if let Some(dir) = directions
            .into_iter()
            .find(|&d| bench_direction_label(d) == value)
        {
            app.state.set_bench_direction(dir);
        }
    })
    .build(k, layer);
    let labels = [
        copy::DIAG_BENCH_SIZE_4M,
        copy::DIAG_BENCH_SIZE_16M,
        copy::DIAG_BENCH_SIZE_64M,
    ];
    let size_idx = BENCH_SIZES
        .iter()
        .position(|&s| s == app.state.diagnostics.bench_size)
        .unwrap_or(1);
    let size_picker = Select::new("diag-bench-size", &labels)
        .label(copy::DIAG_BENCH_SIZE_LABEL)
        .current(Some(labels[size_idx]))
        .disabled(bench_running || app.state.quitting)
        .width(if compact { 84.0 } else { 100.0 })
        .open_state(&app.inputs.bench_size, |app: &mut GuiApp| {
            &mut app.inputs.bench_size
        })
        .on_choose(move |app: &mut GuiApp, value, _| {
            if let Some(i) = labels.iter().position(|&v| v == value) {
                app.state.set_bench_size(BENCH_SIZES[i]);
            }
        })
        .build(k, layer);
    let bench_btn = if bench_running {
        Button::new(copy::STOP)
            .variant(ButtonVariant::Neutral)
            .disabled(bench_stopping)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.stop_bench();
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("diag-bench-stop")
    } else {
        Button::new(copy::DIAG_BENCH_START)
            .variant(ButtonVariant::Contrast)
            .disabled(
                no_peers || app.state.diagnostics.selected_peer.is_none() || app.state.quitting,
            )
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.request_diagnostic(Diagnostic::Bench);
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("diag-bench-start")
    };

    let controls = row()
        .w_full()
        .center_y()
        .gap(if compact { 4.0 } else { 8.0 })
        .flex_wrap()
        .child(dir_picker)
        .child(size_picker)
        .child(spacer())
        .child(bench_btn);

    let mut section = col()
        .key("diag-bench-section")
        .role("region")
        .label(copy::DIAG_BENCH_HEADING)
        .w_full()
        .gap(6.0);
    let summary = match &app.state.diagnostics.bench_run {
        BenchRunState::Done { peer, results } if !results.is_empty() => Some(
            std::iter::once(peer.clone())
                .chain(results.iter().map(|result| {
                    copy::diag_bench_readout(bench_direction_label(result.direction), result.mbps)
                }))
                .collect::<Vec<_>>()
                .join(" · "),
        ),
        _ => None,
    };
    let client = col().w_full().gap(4.0).child(controls).child(readout(
        k,
        Diagnostic::Bench,
        copy::DIAG_BENCH_HINT,
        summary,
    ));
    section = section.child(test_row(k, compact, server_row, client));

    if let DiagServerStatus::Error {
        notice,
        details_expanded,
    } = server
    {
        section = section.child(diag_error_callout(
            "diag-bench-server-error",
            notice,
            *details_expanded,
            |app| app.state.toggle_bench_server_details(),
            |app, tx| {
                let fx = app.state.copy_bench_server_details();
                app.dispatch(fx, tx);
            },
            k,
        ));
    }

    match &app.state.diagnostics.bench_run {
        BenchRunState::Idle => {}
        BenchRunState::Running {
            peer,
            step,
            live,
            stopping,
            ..
        } => {
            if *stopping {
                section = section.child(
                    Progress::new(None)
                        .label(copy::STOPPING)
                        .build(k)
                        .key("diag-bench-progress"),
                );
            } else if let Some(phase) = live {
                let frac = (phase.done as f32 / phase.total.max(1) as f32).clamp(0.0, 1.0);
                let value = copy::diag_bench_live_value(
                    &app::format_size(phase.done),
                    &app::format_size(phase.total),
                    phase.mbps,
                    &phase.route,
                );
                section = section.child(
                    Progress::new(Some(frac))
                        .label(bench_direction_label(phase.direction))
                        .show_value()
                        .value_text(value)
                        .build(k)
                        .key("diag-bench-progress"),
                );
            } else {
                let step_text = if *step == Step::Transferring {
                    copy::DIAG_STEP_BENCHMARKING.to_owned()
                } else {
                    step_label(*step, Some(peer), true)
                };
                let status = copy::diag_bench_running(peer, &step_text);
                section = section.child(
                    Progress::new(None)
                        .label(status)
                        .build(k)
                        .key("diag-bench-progress"),
                );
            }
        }
        BenchRunState::Done { .. } => {}
        BenchRunState::Error {
            notice,
            details_expanded,
            ..
        } => {
            section = section.child(diag_error_callout(
                "diag-bench-run-error",
                notice,
                *details_expanded,
                |app| app.state.toggle_bench_run_details(),
                |app, tx| {
                    let fx = app.state.copy_bench_run_details();
                    app.dispatch(fx, tx);
                },
                k,
            ));
        }
    }

    section
}

fn diag_error_callout(
    key: &str,
    notice: &crate::errors::ErrorNotice,
    details_expanded: bool,
    on_toggle: impl Fn(&mut GuiApp) + 'static,
    on_copy: impl Fn(&mut GuiApp, &mut Tx) + 'static,
    k: &Kit,
) -> El {
    let c = &k.c;
    let mut callout = Callout::danger()
        .description(notice.message.clone())
        .role("alert");
    if details_expanded && !notice.details.is_empty() {
        callout = callout.child(
            el().w_full()
                .px(10.0)
                .py(8.0)
                .radius(k.radius.sm)
                .fill(c.bg_base)
                .border(1.0, c.border_base)
                .child(
                    text(notice.details.as_str())
                        .font(k.ty.mono)
                        .color(c.text_base)
                        .wrap_anywhere()
                        .w_full(),
                ),
        );
    }
    if !notice.details.is_empty() {
        let label = if details_expanded {
            copy::HIDE_DETAILS
        } else {
            copy::SHOW_DETAILS
        };
        callout = callout
            .action(
                Button::new(label)
                    .variant(ButtonVariant::Ghost)
                    .press_on_return(true)
                    .on_press(on_toggle)
                    .build(k)
                    .key(format!("{key}-details-toggle")),
            )
            .action(
                Button::new(copy::COPY_DETAILS)
                    .variant(ButtonVariant::Ghost)
                    .press_on_return(true)
                    .on_press(on_copy)
                    .build(k)
                    .key(format!("{key}-copy-details")),
            );
    }
    callout.build(k).key(key)
}
