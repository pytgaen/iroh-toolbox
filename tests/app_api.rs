//! End-to-end tests of the public `iroh_toolbox::app` interface over a local
//! loopback `iroh-relay` (never contacts public relays).
use std::{
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use iroh_toolbox::app::{
    BenchDirection, ChatAdmission, ChatCommand, ChatEvent, ChatOfferStatus, Code, DiagnosticEvent,
    Event, Failure, FailureKind, IncomingStatus, Job, Outcome, PeerRefusal, Question, Reply,
    Request, Step, Toolbox, Warning,
};

/// Serializes tests in this integration binary because `Toolbox::open` attaches
/// a process-wide console sink and tests configure process env vars.
static SERIAL: Mutex<()> = Mutex::new(());

struct LocalRelay {
    child: Child,
    url: String,
    token: Option<String>,
    _dir: tempfile::TempDir,
}

impl LocalRelay {
    fn start(token: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let access = token.map_or(String::new(), |tok| {
            format!("access.shared_token = [{tok:?}]\n")
        });
        let config = dir.path().join("relay.toml");
        std::fs::write(
            &config,
            format!(
                "http_bind_addr = \"127.0.0.1:{port}\"\n{access}enable_quic_addr_discovery = false\nenable_metrics = false\n"
            ),
        )
        .unwrap();
        let binary = std::env::var_os("IROH_TEST_RELAY_BINARY")
            .filter(|v| !v.is_empty())
            .expect("IROH_TEST_RELAY_BINARY must point to the official iroh-relay");
        let child = Command::new(binary)
            .args(["--dev", "--config-path"])
            .arg(&config)
            .env("RUST_LOG", "off")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "local relay did not start on port {port}"
            );
            thread::sleep(Duration::from_millis(20));
        }
        Self {
            child,
            url: format!("http://127.0.0.1:{port}"),
            token: token.map(str::to_owned),
            _dir: dir,
        }
    }

    fn write_config(&self, dir: &Path) -> PathBuf {
        let path = dir.join("toolbox.toml");
        let mut content = format!("[relay]\nurl = {:?}\n", self.url);
        if let Some(token) = &self.token {
            content.push_str(&format!("[access]\nshared_token = {token:?}\n"));
        }
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for LocalRelay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn partial_dirs(parent: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(parent)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".iroh-partial-")
        })
        .collect()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}

/// A job and its events, in order.
struct Running {
    job: Job,
    events: mpsc::Receiver<Event>,
}

impl Running {
    fn start(toolbox: &Toolbox, request: Request) -> Self {
        let (tx, events) = mpsc::channel();
        let job = toolbox.start(request, move |event| {
            let _ = tx.send(event);
        });
        Self { job, events }
    }

    /// The first value `pick` takes from the next events.
    fn until<T>(&self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(event) = self.events.recv_timeout(left) else {
                panic!("the expected event did not come; got {seen:?}");
            };
            // Progress would hide the rest of a failure's story.
            if !matches!(event, Event::Progress { .. }) {
                seen.push(format!("{event:?}"));
            }
            if let Some(value) = pick(event) {
                return value;
            }
        }
    }

    fn code(&self) -> Code {
        self.until(|event| match event {
            Event::Code(code) => Some(code),
            _ => None,
        })
    }

    fn number(&self) -> (String, Reply<String>) {
        self.until(|event| match event {
            Event::Ask(Question::Number { mine, reply, .. }) => Some((mine, reply)),
            _ => None,
        })
    }

    fn step(&self, step: Step) {
        self.until(|event| matches!(event, Event::Step(seen) if seen == step).then_some(()));
    }

    fn received_bytes(&self, least: u64) {
        self.until(|event| {
            matches!(event, Event::Progress { done, .. } if done >= least).then_some(())
        });
    }

    fn end(&self) -> Result<Outcome, Failure> {
        self.until(|event| match event {
            Event::Finished(result) => Some(result),
            _ => None,
        })
    }

    fn failure(&self) -> FailureKind {
        self.end().unwrap_err().kind
    }
}

/// Types each machine's number on the other one.
fn confirm_numbers(host: &Running, joiner: &Running) {
    let ((host_mine, host_reply), (joiner_mine, joiner_reply)) = (host.number(), joiner.number());
    host_reply.answer(joiner_mine);
    joiner_reply.answer(host_mine);
}

/// Writes both peer books the way `pair` would have left them, once both
/// machines have an identity.
fn pair_homes(one: (&Path, &str), other: (&Path, &str)) {
    let public = |home: &Path| {
        let file = std::fs::read_to_string(home.join("identity")).unwrap();
        let identity: toml::Table = toml::from_str(&file).unwrap();
        let seed: [u8; 32] = hex::decode(identity["machine_seed"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let machine = iroh::SecretKey::from_bytes(&seed).public().to_z32();
        (machine, identity["salt"].as_str().unwrap().to_owned())
    };
    for ((home, _), (peer_home, name)) in [(one, other), (other, one)] {
        let (machine, salt) = public(peer_home);
        let path = home.join("peers.toml");
        std::fs::write(
            &path,
            format!(
                "[peers.{name}]\nmachine = {machine:?}\nsalt = {salt:?}\nannounced = {name:?}\npaired = \"2026-11-01T10:12:00Z\"\n"
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
}

/// Runs a paired SendWithCode + ReceiveWithCode between two `Toolbox` jobs,
/// verifying number exchange, progress, completion and zero leaked secrets.
#[test]
#[ignore = "requires an official iroh-relay binary"]
fn app_code_flows_stop_resume_replace_and_keep_secrets_out_of_logs() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let token = "app-api-secret-token-98765";
    let relay = LocalRelay::start(Some(token));
    let work = tempfile::tempdir().unwrap();
    let cfg = relay.write_config(work.path());
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();

    // 1. Stop SendWithCode while waiting for peer -> Stopped, Finished once and last.
    let src = work.path().join("hello.txt");
    std::fs::write(&src, b"hello from app").unwrap();
    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (fin_tx, fin_rx) = mpsc::channel::<Result<Outcome, Failure>>();
    let after_finish = Arc::new(Mutex::new(0usize));
    let finished_count = Arc::new(Mutex::new(0usize));
    let af = Arc::clone(&after_finish);
    let fc = Arc::clone(&finished_count);
    let job = toolbox.start(Request::SendWithCode { path: src.clone() }, move |event| {
        if *fc.lock().unwrap() > 0 {
            *af.lock().unwrap() += 1;
        }
        match event {
            Event::Code(code) => {
                let _ = code_tx.send(code);
            }
            Event::Finished(res) => {
                *fc.lock().unwrap() += 1;
                let _ = fin_tx.send(res);
            }
            _ => {}
        }
    });
    let stopped_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    job.stop();
    let res = fin_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(res.unwrap_err().kind, FailureKind::Stopped { kept: None });
    assert_eq!(*finished_count.lock().unwrap(), 1);
    assert_eq!(*after_finish.lock().unwrap(), 0);

    // 2. Stop ReceiveWithCode while waiting for peer -> Stopped, kept: None, no partial dir.
    let early_out = work.path().join("early");
    std::fs::create_dir(&early_out).unwrap();
    let (wait_tx, wait_rx) = mpsc::channel::<()>();
    let (fin_tx, fin_rx) = mpsc::channel::<Result<Outcome, Failure>>();
    let unused_code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
    let recv_job = toolbox.start(
        Request::ReceiveWithCode {
            code: unused_code.clone(),
            folder: early_out.clone(),
        },
        move |event| match event {
            Event::Step(Step::WaitingForPeer) => {
                let _ = wait_tx.send(());
            }
            Event::Finished(res) => {
                let _ = fin_tx.send(res);
            }
            _ => {}
        },
    );
    wait_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    recv_job.stop();
    let res = fin_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(res.unwrap_err().kind, FailureKind::Stopped { kept: None });
    assert!(partial_dirs(&early_out).is_empty());

    // 3. Full SendWithCode + ReceiveWithCode with 6-digit number exchange.
    let dest = work.path().join("dest");
    std::fs::create_dir(&dest).unwrap();
    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (s_num_tx, s_num_rx) = mpsc::channel::<(String, iroh_toolbox::app::Reply<String>)>();
    let (s_fin_tx, s_fin_rx) = mpsc::channel::<Result<Outcome, Failure>>();
    let _sender =
        toolbox.start(
            Request::SendWithCode { path: src.clone() },
            move |event| match event {
                Event::Code(code) => {
                    let _ = code_tx.send(code);
                }
                Event::Ask(Question::Number { mine, reply, .. }) => {
                    let _ = s_num_tx.send((mine, reply));
                }
                Event::Finished(res) => {
                    let _ = s_fin_tx.send(res);
                }
                _ => {}
            },
        );
    let transfer_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let (r_num_tx, r_num_rx) = mpsc::channel::<(String, iroh_toolbox::app::Reply<String>)>();
    let (r_fin_tx, r_fin_rx) = mpsc::channel::<Result<Outcome, Failure>>();
    let _receiver = toolbox.start(
        Request::ReceiveWithCode {
            code: transfer_code.clone(),
            folder: dest.clone(),
        },
        move |event| match event {
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = r_num_tx.send((mine, reply));
            }
            Event::Finished(res) => {
                let _ = r_fin_tx.send(res);
            }
            _ => {}
        },
    );
    let (s_mine, s_reply) = s_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let (r_mine, r_reply) = r_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    assert_ne!(s_mine, r_mine);
    s_reply.answer(r_mine.clone());
    r_reply.answer(s_mine.clone());

    let recv_outcome = r_fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    let send_outcome = s_fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(matches!(recv_outcome, Outcome::Received { files: 1, .. }));
    assert!(matches!(
        send_outcome,
        Outcome::SentWithCode { files: 1, .. }
    ));
    assert_eq!(
        std::fs::read(dest.join("hello.txt")).unwrap(),
        b"hello from app"
    );

    // 4. Existing file: decline replacement -> Destination failure, original kept;
    //    then accept replacement -> file updated.
    std::fs::write(&src, b"updated content").unwrap();
    for accept in [false, true] {
        let (code_tx, code_rx) = mpsc::channel::<Code>();
        let (s_num_tx, s_num_rx) = mpsc::channel();
        let (s_fin_tx, s_fin_rx) = mpsc::channel();
        let _sender =
            toolbox.start(
                Request::SendWithCode { path: src.clone() },
                move |event| match event {
                    Event::Code(code) => {
                        let _ = code_tx.send(code);
                    }
                    Event::Ask(Question::Number { mine, reply, .. }) => {
                        let _ = s_num_tx.send((mine, reply));
                    }
                    Event::Finished(res) => {
                        let _ = s_fin_tx.send(res);
                    }
                    _ => {}
                },
            );
        let code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();
        let (r_num_tx, r_num_rx) = mpsc::channel();
        let (r_fin_tx, r_fin_rx) = mpsc::channel();
        let replaced_seen = Arc::new(Mutex::new(Vec::new()));
        let rep = Arc::clone(&replaced_seen);
        let _receiver = toolbox.start(
            Request::ReceiveWithCode {
                code,
                folder: dest.clone(),
            },
            move |event| match event {
                Event::Ask(Question::Number { mine, reply, .. }) => {
                    let _ = r_num_tx.send((mine, reply));
                }
                Event::Ask(Question::Replace {
                    replaced, reply, ..
                }) => {
                    *rep.lock().unwrap() = replaced;
                    reply.answer(accept);
                }
                Event::Finished(res) => {
                    let _ = r_fin_tx.send(res);
                }
                _ => {}
            },
        );
        let (s_mine, s_reply) = s_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
        let (r_mine, r_reply) = r_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
        s_reply.answer(r_mine);
        r_reply.answer(s_mine);

        let recv_res = r_fin_rx.recv_timeout(Duration::from_secs(20)).unwrap();
        let _ = s_fin_rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(*replaced_seen.lock().unwrap(), [PathBuf::from("hello.txt")]);
        if accept {
            assert!(recv_res.is_ok());
            assert_eq!(
                std::fs::read(dest.join("hello.txt")).unwrap(),
                b"updated content"
            );
        } else {
            // The code was used: another folder alone would not help.
            assert_eq!(recv_res.unwrap_err().kind, FailureKind::DestinationCodeUsed);
            assert_eq!(
                std::fs::read(dest.join("hello.txt")).unwrap(),
                b"hello from app"
            );
        }
    }

    // Check logs from steps 1-4 BEFORE dropping this Toolbox instance.
    let logs_1_4 = toolbox.recent_logs().join("\n");
    assert!(
        !logs_1_4.contains(token),
        "relay token leaked in logs: {logs_1_4}"
    );
    for code in [&stopped_code, &transfer_code] {
        assert!(
            !logs_1_4.contains(code.as_str()),
            "code leaked in logs: {logs_1_4}"
        );
    }
    for number in [&s_mine, &r_mine] {
        assert!(
            !logs_1_4.contains(number.as_str()),
            "confirmation number leaked in logs: {logs_1_4}"
        );
    }

    // 5. Stop midway during download -> kept: Some(bytes > 0), nothing published,
    //    then resume completes and verifies.
    // Drop the runtime before mutating process environment to avoid setenv/getenv races.
    drop(toolbox);
    drop(rt);
    let big_src = work.path().join("big.bin");
    let big_data: Vec<u8> = (0..(4 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&big_src, &big_data).unwrap();
    let resume_dir = work.path().join("resume");
    std::fs::create_dir(&resume_dir).unwrap();
    // Slow down serving (debug-only test hook) so stop catches an active download.
    // SAFETY: serialized by SERIAL with no background runtime threads alive.
    unsafe { std::env::set_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS", "5") };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();

    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (s_num_tx, s_num_rx) = mpsc::channel();
    let (s_fin_tx, s_fin_rx) = mpsc::channel();
    let _sender = toolbox.start(
        Request::SendWithCode { path: big_src },
        move |event| match event {
            Event::Code(code) => {
                let _ = code_tx.send(code);
            }
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = s_num_tx.send((mine, reply));
            }
            Event::Finished(res) => {
                let _ = s_fin_tx.send(res);
            }
            _ => {}
        },
    );
    let resume_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let (r_num_tx, r_num_rx) = mpsc::channel();
    let (prog_tx, prog_rx) = mpsc::channel::<u64>();
    let (r_fin_tx, r_fin_rx) = mpsc::channel();
    let recv_job = toolbox.start(
        Request::ReceiveWithCode {
            code: resume_code.clone(),
            folder: resume_dir.clone(),
        },
        move |event| match event {
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = r_num_tx.send((mine, reply));
            }
            Event::Progress { done, .. } if done > 0 => {
                let _ = prog_tx.send(done);
            }
            Event::Finished(res) => {
                let _ = r_fin_tx.send(res);
            }
            _ => {}
        },
    );
    let (s_mine, s_reply) = s_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let (r_mine, r_reply) = r_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    s_reply.answer(r_mine.clone());
    r_reply.answer(s_mine.clone());

    let first_bytes = prog_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    assert!(first_bytes > 0);
    recv_job.stop();
    let stopped_res = r_fin_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    match stopped_res.unwrap_err().kind {
        FailureKind::Stopped { kept: Some(kept) } => assert!(kept > 0, "kept={kept}"),
        other => panic!("expected Stopped with kept bytes, got {other:?}"),
    }
    assert!(!resume_dir.join("big.bin").exists());
    assert_eq!(partial_dirs(&resume_dir).len(), 1);

    // Resume with the same code: no number question asked!
    let (r_fin_tx, r_fin_rx) = mpsc::channel();
    let asked_again = Arc::new(Mutex::new(false));
    let asked_c = Arc::clone(&asked_again);
    let _resumed = toolbox.start(
        Request::ReceiveWithCode {
            code: resume_code.clone(),
            folder: resume_dir.clone(),
        },
        move |event| match event {
            Event::Ask(_) => {
                *asked_c.lock().unwrap() = true;
            }
            Event::Finished(res) => {
                let _ = r_fin_tx.send(res);
            }
            _ => {}
        },
    );
    let resumed_outcome = r_fin_rx
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    assert!(matches!(
        resumed_outcome,
        Outcome::Received { files: 1, .. }
    ));
    assert!(!*asked_again.lock().unwrap());
    assert!(
        s_fin_rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .is_ok()
    );
    assert_eq!(std::fs::read(resume_dir.join("big.bin")).unwrap(), big_data);
    assert!(partial_dirs(&resume_dir).is_empty());

    // 6. Verify NO code words, confirmation numbers or relay tokens appear in captured logs.
    let logs = toolbox.recent_logs().join("\n");
    assert!(!logs.contains(token), "relay token leaked in logs: {logs}");
    for code in [&stopped_code, &transfer_code, &resume_code] {
        assert!(!logs.contains(code.as_str()), "code leaked in logs: {logs}");
    }
    for number in [&s_mine, &r_mine] {
        assert!(
            !logs.contains(number.as_str()),
            "confirmation number leaked in logs: {logs}"
        );
    }
    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no background runtime threads alive.
    unsafe { std::env::remove_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS") };
}

/// Tests paired-machine `Inbox` and `SendToPeer` between `Toolbox` and the real
/// CLI binary in a separate `IROH_TOOLBOX_HOME` over a local loopback relay.
#[cfg(unix)]
#[test]
#[ignore = "requires an official iroh-relay binary and Unix PTYs"]
fn app_and_cli_paired_inbox_and_send_both_directions() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let relay = LocalRelay::start(None);
    let work = tempfile::tempdir().unwrap();
    let app_home = work.path().join("app-home");
    let cli_home = work.path().join("cli-home");
    std::fs::create_dir_all(&app_home).unwrap();
    std::fs::create_dir_all(&cli_home).unwrap();
    let cfg = relay.write_config(work.path());

    // Set app home before spawning runtime threads.
    // SAFETY: serialized by SERIAL with no runtime threads alive yet.
    unsafe { std::env::set_var("IROH_TOOLBOX_HOME", &app_home) };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();

    // Initialize both machine identities and name them.
    rt.block_on(toolbox.rename_machine("app-box".into()))
        .unwrap();
    let _ = rt.block_on(toolbox.machine()).unwrap();

    let cli = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"));
        cmd.env("IROH_TOOLBOX_HOME", &cli_home)
            .args(["--config", cfg.to_str().unwrap()])
            .args(args);
        cmd
    };
    assert!(
        cli(&["id", "rename", "cli-box"])
            .status()
            .unwrap()
            .success()
    );
    assert!(cli(&["id"]).status().unwrap().success());

    // Pair app (host) with CLI (joiner) via real Python PTY on the CLI side!
    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (num_tx, num_rx) = mpsc::channel::<(String, iroh_toolbox::app::Reply<String>)>();
    let (fin_tx, fin_rx) = mpsc::channel::<Result<Outcome, Failure>>();
    let _pair_job = toolbox.start(Request::Pair { code: None }, move |event| match event {
        Event::Code(code) => {
            let _ = code_tx.send(code);
        }
        Event::Ask(Question::Number { mine, reply, .. }) => {
            let _ = num_tx.send((mine, reply));
        }
        Event::Finished(res) => {
            let _ = fin_tx.send(res);
        }
        _ => {}
    });
    let pair_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    // Drive CLI `pair code:` in a PTY via Python (Linux/macOS).
    let py_script = r#"
import os, pty, select, subprocess, sys, time
code = sys.argv[1]
app_num_file = sys.argv[2]
cli_num_file = sys.argv[3]
cmd = sys.argv[4:]
master, slave = pty.openpty()
proc = subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave, close_fds=True)
os.close(slave)
buf = ""
sent_code = False
wrote_num = False
sent_num = False
deadline = time.time() + 30
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.1)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk.decode("utf-8", "replace")
    if not sent_code and "Code:" in buf:
        os.write(master, (code + "\n").encode())
        sent_code = True
    if not wrote_num and "Your confirmation number:" in buf:
        for line in buf.splitlines():
            if "Your confirmation number:" in line:
                num = line.split("Your confirmation number:", 1)[1].strip()
                with open(cli_num_file, "w") as f:
                    f.write(num)
                wrote_num = True
                break
    if wrote_num and not sent_num and os.path.exists(app_num_file):
        with open(app_num_file) as f:
            app_num = f.read().strip()
        if app_num and "Their confirmation number" in buf:
            os.write(master, (app_num + "\n").encode())
            sent_num = True
    if proc.poll() is not None:
        break
rc = proc.wait(timeout=10)
os.close(master)
if rc != 0:
    sys.stderr.write(buf)
sys.exit(rc)
"#;
    let app_num_file = work.path().join("app.num");
    let cli_num_file = work.path().join("cli.num");
    let py = Command::new("python3")
        .args(["-c", py_script])
        .arg(pair_code.as_str())
        .arg(&app_num_file)
        .arg(&cli_num_file)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args(["--config", cfg.to_str().unwrap(), "pair", "code:"])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let (app_mine, app_reply) = num_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&app_num_file, &app_mine).unwrap();
    let start = Instant::now();
    let cli_mine = loop {
        if let Ok(text) = std::fs::read_to_string(&cli_num_file)
            && !text.trim().is_empty()
        {
            break text.trim().to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "CLI number missing"
        );
        thread::sleep(Duration::from_millis(50));
    };
    app_reply.answer(cli_mine);

    let pair_outcome = fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(matches!(
        pair_outcome,
        Outcome::Paired {
            peer,
            confirmed: true
        } if peer.name == "cli-box"
    ));
    let py_out = py.wait_with_output().unwrap();
    assert!(
        py_out.status.success(),
        "CLI pair failed: {}",
        String::from_utf8_lossy(&py_out.stderr)
    );

    // 1. App Inbox receives from CLI `send PATH peer:app-box`.
    let inbox_dir = work.path().join("app-inbox");
    std::fs::create_dir(&inbox_dir).unwrap();
    let (ready_tx, ready_rx) = mpsc::channel();
    let (inc_tx, inc_rx) = mpsc::channel();
    let (inbox_fin_tx, inbox_fin_rx) = mpsc::channel();
    let inbox_job = toolbox.start(
        Request::Inbox {
            folder: inbox_dir.clone(),
        },
        move |event| match event {
            Event::Step(Step::WaitingForPeer) => {
                let _ = ready_tx.send(());
            }
            Event::Incoming(inc) => {
                let _ = inc_tx.send(inc);
            }
            Event::Finished(res) => {
                let _ = inbox_fin_tx.send(res);
            }
            _ => {}
        },
    );
    ready_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    // Another Inbox in the same home fails with SlotBusy.
    let (busy_tx, busy_rx) = mpsc::channel();
    let _busy_job = toolbox.start(
        Request::Inbox {
            folder: inbox_dir.clone(),
        },
        move |event| {
            if let Event::Finished(res) = event {
                let _ = busy_tx.send(res);
            }
        },
    );
    assert_eq!(
        busy_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap_err()
            .kind,
        FailureKind::SlotBusy
    );

    let cli_file = work.path().join("note.txt");
    std::fs::write(&cli_file, b"from cli to app").unwrap();
    let out = cli(&["send", cli_file.to_str().unwrap(), "peer:app-box"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cli send failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(inbox_dir.join("note.txt")).unwrap(),
        b"from cli to app"
    );
    let mut saw_received = false;
    while let Ok(inc) = inc_rx.recv_timeout(Duration::from_millis(500)) {
        if matches!(inc.status, IncomingStatus::Received { files: 1, .. }) {
            saw_received = true;
            break;
        }
    }
    assert!(saw_received, "inbox did not emit IncomingStatus::Received");

    inbox_job.stop();
    assert_eq!(
        inbox_fin_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap(),
        Outcome::InboxStopped
    );

    // 2. App SendToPeer -> CLI `receive --inbox`.
    let cli_inbox_dir = work.path().join("cli-inbox");
    std::fs::create_dir(&cli_inbox_dir).unwrap();
    let mut cli_inbox = cli(&[
        "receive",
        "--inbox",
        "--output",
        cli_inbox_dir.to_str().unwrap(),
    ])
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    // Wait for CLI inbox to announce readiness and keep draining its stderr.
    let (cli_ready_tx, cli_ready_rx) = mpsc::channel();
    let stderr = cli_inbox.stderr.take().unwrap();
    let stderr_reader = thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("Receiving into ") {
                let _ = cli_ready_tx.send(());
            }
        }
    });
    cli_ready_rx
        .recv_timeout(Duration::from_secs(15))
        .expect("CLI inbox did not become ready");

    let app_file = work.path().join("report.txt");
    std::fs::write(&app_file, b"from app to cli").unwrap();
    let (s_tx, s_rx) = mpsc::channel();
    let _s_job = toolbox.start(
        Request::SendToPeer {
            path: app_file.clone(),
            peer: "cli-box".into(),
        },
        move |event| {
            if let Event::Finished(res) = event {
                let _ = s_tx.send(res);
            }
        },
    );
    let sent = s_rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
    assert!(matches!(
        sent,
        Outcome::SentToPeer {
            identical: false,
            files: 1,
            ..
        }
    ));
    assert_eq!(
        std::fs::read(cli_inbox_dir.join("report.txt")).unwrap(),
        b"from app to cli"
    );

    // Modified file with same name -> PeerRefused(Exists).
    std::fs::write(&app_file, b"modified report").unwrap();
    let (s_tx, s_rx) = mpsc::channel();
    let _s_job = toolbox.start(
        Request::SendToPeer {
            path: app_file.clone(),
            peer: "cli-box".into(),
        },
        move |event| {
            if let Event::Finished(res) = event {
                let _ = s_tx.send(res);
            }
        },
    );
    assert_eq!(
        s_rx.recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap_err()
            .kind,
        FailureKind::PeerRefused {
            peer: "cli-box".into(),
            reason: PeerRefusal::Exists,
        }
    );

    // Remove app-box on CLI -> NotPaired.
    assert!(cli(&["peers", "rm", "app-box"]).status().unwrap().success());
    let (s_tx, s_rx) = mpsc::channel();
    let _s_job = toolbox.start(
        Request::SendToPeer {
            path: app_file.clone(),
            peer: "cli-box".into(),
        },
        move |event| {
            if let Event::Finished(res) = event {
                let _ = s_tx.send(res);
            }
        },
    );
    assert_eq!(
        s_rx.recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap_err()
            .kind,
        FailureKind::NotPaired {
            peer: "cli-box".into(),
        }
    );

    let _ = cli_inbox.kill();
    let _ = cli_inbox.wait();
    let _ = stderr_reader.join();

    // Verify no pairing code leaked in captured logs.
    let logs = toolbox.recent_logs().join("\n");
    assert!(
        !logs.contains(pair_code.as_str()),
        "pair code leaked: {logs}"
    );
    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::remove_var("IROH_TOOLBOX_HOME") };
}

/// Tests bidirectional app <-> CLI code flows over a local loopback relay:
/// - CLI creates pairing code -> App joins;
/// - App SendWithCode -> CLI `receive code:`;
/// - CLI `send` -> App ReceiveWithCode;
/// - Wrong code refusal (`FailureKind::WrongCode`) and `--no-verify` refusal, named
///   `FailureKind::NumberSkipped` only by the side that can tell;
/// - Stop midway + `Toolbox::discard` removing partial data.
#[cfg(unix)]
#[test]
#[ignore = "requires an official iroh-relay binary and Unix PTYs"]
fn app_and_cli_code_flows_both_directions_wrong_code_and_discard() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let relay = LocalRelay::start(None);
    let work = tempfile::tempdir().unwrap();
    let app_home = work.path().join("app-home");
    let cli_home = work.path().join("cli-home");
    std::fs::create_dir_all(&app_home).unwrap();
    std::fs::create_dir_all(&cli_home).unwrap();
    let cfg = relay.write_config(work.path());

    // SAFETY: serialized by SERIAL with no runtime threads alive yet.
    unsafe { std::env::set_var("IROH_TOOLBOX_HOME", &app_home) };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();

    rt.block_on(toolbox.rename_machine("app-side".into()))
        .unwrap();
    let _ = rt.block_on(toolbox.machine()).unwrap();

    let cli = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"));
        cmd.env("IROH_TOOLBOX_HOME", &cli_home)
            .args(["--config", cfg.to_str().unwrap()])
            .args(args);
        cmd
    };
    assert!(
        cli(&["id", "rename", "cli-side"])
            .status()
            .unwrap()
            .success()
    );
    assert!(cli(&["id"]).status().unwrap().success());

    // Helper script when CLI creates the code (`pair` or `send`):
    // extracts `Code: ...` into code_file, `Your confirmation number: ...` into cli_num_file,
    // then feeds app_num_file when `Their confirmation number` appears.
    let cli_creates_code_py = r#"
import os, pty, re, select, subprocess, sys, time
code_file, app_num_file, cli_num_file = sys.argv[1], sys.argv[2], sys.argv[3]
cmd = sys.argv[4:]
master, slave = pty.openpty()
proc = subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave, close_fds=True)
os.close(slave)
buf = ""
wrote_code = False
wrote_num = False
sent_num = False
deadline = time.time() + 40
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk.decode("utf-8", "replace")
    if not wrote_code:
        m = re.search(r"Code:\s*([a-z]+(?:-[a-z]+){5})", buf)
        if m:
            with open(code_file, "w") as f:
                f.write(m.group(1))
            wrote_code = True
    if not wrote_num:
        m = re.search(r"Your confirmation number:\s*([0-9]{3} [0-9]{3})", buf)
        if m:
            with open(cli_num_file, "w") as f:
                f.write(m.group(1))
            wrote_num = True
    if wrote_num and not sent_num and os.path.exists(app_num_file):
        with open(app_num_file) as f:
            app_num = f.read().strip()
        if app_num and "Their confirmation number" in buf:
            os.write(master, (app_num + "\n").encode())
            sent_num = True
    if proc.poll() is not None:
        break
rc = proc.wait(timeout=10)
os.close(master)
if rc != 0:
    sys.stderr.write(buf)
sys.exit(rc)
"#;

    // Helper script when CLI joins a code (`receive code:`):
    // feeds code at `Code:`, extracts CLI confirmation number, feeds App confirmation number.
    let cli_joins_code_py = r#"
import os, pty, re, select, subprocess, sys, time
code, app_num_file, cli_num_file = sys.argv[1], sys.argv[2], sys.argv[3]
cmd = sys.argv[4:]
master, slave = pty.openpty()
proc = subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave, close_fds=True)
os.close(slave)
buf = ""
sent_code = False
wrote_num = False
sent_num = False
deadline = time.time() + 40
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk.decode("utf-8", "replace")
    if not sent_code and "Code:" in buf:
        os.write(master, (code + "\n").encode())
        sent_code = True
    if not wrote_num:
        m = re.search(r"Your confirmation number:\s*([0-9]{3} [0-9]{3})", buf)
        if m:
            with open(cli_num_file, "w") as f:
                f.write(m.group(1))
            wrote_num = True
    if wrote_num and not sent_num and os.path.exists(app_num_file):
        with open(app_num_file) as f:
            app_num = f.read().strip()
        if app_num and "Their confirmation number" in buf:
            os.write(master, (app_num + "\n").encode())
            sent_num = True
    if proc.poll() is not None:
        break
rc = proc.wait(timeout=10)
os.close(master)
if rc != 0:
    sys.stderr.write(buf)
sys.exit(rc)
"#;

    let wait_file = |path: &Path| -> String {
        let start = Instant::now();
        loop {
            if let Ok(text) = std::fs::read_to_string(path)
                && !text.trim().is_empty()
            {
                return text.trim().to_owned();
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "timed out waiting for {}",
                path.display()
            );
            thread::sleep(Duration::from_millis(40));
        }
    };

    // 1. Pairing direction 2: CLI creates code (`pair`) -> App joins (`Request::Pair { code: Some }`).
    let pair_code_file = work.path().join("pair.code");
    let pair_app_num = work.path().join("pair-app.num");
    let pair_cli_num = work.path().join("pair-cli.num");
    let py_pair = Command::new("python3")
        .args(["-c", cli_creates_code_py])
        .arg(&pair_code_file)
        .arg(&pair_app_num)
        .arg(&pair_cli_num)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args(["--config", cfg.to_str().unwrap(), "pair"])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let cli_pair_code = Code::parse(&wait_file(&pair_code_file)).unwrap();
    let (num_tx, num_rx) = mpsc::channel();
    let (fin_tx, fin_rx) = mpsc::channel();
    let _pair_job = toolbox.start(
        Request::Pair {
            code: Some(cli_pair_code.clone()),
        },
        move |event| match event {
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = num_tx.send((mine, reply));
            }
            Event::Finished(res) => {
                let _ = fin_tx.send(res);
            }
            _ => {}
        },
    );
    let (app_mine, app_reply) = num_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&pair_app_num, &app_mine).unwrap();
    let cli_mine = wait_file(&pair_cli_num);
    app_reply.answer(cli_mine);

    let pair_outcome = fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(matches!(
        pair_outcome,
        Outcome::Paired {
            peer,
            confirmed: true
        } if peer.name == "cli-side"
    ));
    let py_pair_out = py_pair.wait_with_output().unwrap();
    assert!(
        py_pair_out.status.success(),
        "CLI host pair failed: {}",
        String::from_utf8_lossy(&py_pair_out.stderr)
    );

    // 2. Send with code direction 1: App SendWithCode -> CLI `receive code:`.
    let app_src = work.path().join("from-app.txt");
    std::fs::write(&app_src, b"payload sent by app with code").unwrap();
    let cli_recv_dir = work.path().join("cli-recv");
    std::fs::create_dir(&cli_recv_dir).unwrap();

    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (num_tx, num_rx) = mpsc::channel();
    let (fin_tx, fin_rx) = mpsc::channel();
    let _app_sender = toolbox.start(
        Request::SendWithCode {
            path: app_src.clone(),
        },
        move |event| match event {
            Event::Code(code) => {
                let _ = code_tx.send(code);
            }
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = num_tx.send((mine, reply));
            }
            Event::Finished(res) => {
                let _ = fin_tx.send(res);
            }
            _ => {}
        },
    );
    let send_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let sc_app_num = work.path().join("sc-app.num");
    let sc_cli_num = work.path().join("sc-cli.num");
    let py_recv = Command::new("python3")
        .args(["-c", cli_joins_code_py])
        .arg(send_code.as_str())
        .arg(&sc_app_num)
        .arg(&sc_cli_num)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "receive",
            "code:",
            "--output",
            cli_recv_dir.to_str().unwrap(),
        ])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let (app_mine, app_reply) = num_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&sc_app_num, &app_mine).unwrap();
    let cli_mine = wait_file(&sc_cli_num);
    app_reply.answer(cli_mine);

    let send_outcome = fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(matches!(
        send_outcome,
        Outcome::SentWithCode { files: 1, .. }
    ));
    let py_recv_out = py_recv.wait_with_output().unwrap();
    assert!(
        py_recv_out.status.success(),
        "CLI receive code failed: {}",
        String::from_utf8_lossy(&py_recv_out.stderr)
    );
    assert_eq!(
        std::fs::read(cli_recv_dir.join("from-app.txt")).unwrap(),
        b"payload sent by app with code"
    );

    // 3. Send with code direction 2: CLI `send` -> App ReceiveWithCode.
    let cli_src = work.path().join("from-cli.txt");
    std::fs::write(&cli_src, b"payload sent by cli with code").unwrap();
    let app_recv_dir = work.path().join("app-recv");
    std::fs::create_dir(&app_recv_dir).unwrap();

    let cs_code_file = work.path().join("cs.code");
    let cs_app_num = work.path().join("cs-app.num");
    let cs_cli_num = work.path().join("cs-cli.num");
    let py_send = Command::new("python3")
        .args(["-c", cli_creates_code_py])
        .arg(&cs_code_file)
        .arg(&cs_app_num)
        .arg(&cs_cli_num)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "send",
            cli_src.to_str().unwrap(),
        ])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let cli_send_code = Code::parse(&wait_file(&cs_code_file)).unwrap();
    let (num_tx, num_rx) = mpsc::channel();
    let (fin_tx, fin_rx) = mpsc::channel();
    let _app_receiver = toolbox.start(
        Request::ReceiveWithCode {
            code: cli_send_code.clone(),
            folder: app_recv_dir.clone(),
        },
        move |event| match event {
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = num_tx.send((mine, reply));
            }
            Event::Finished(res) => {
                let _ = fin_tx.send(res);
            }
            _ => {}
        },
    );
    let (app_mine, app_reply) = num_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&cs_app_num, &app_mine).unwrap();
    let cli_mine = wait_file(&cs_cli_num);
    app_reply.answer(cli_mine);

    let recv_outcome = fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(matches!(recv_outcome, Outcome::Received { files: 1, .. }));
    let py_send_out = py_send.wait_with_output().unwrap();
    assert!(
        py_send_out.status.success(),
        "CLI send failed: {}",
        String::from_utf8_lossy(&py_send_out.stderr)
    );
    assert_eq!(
        std::fs::read(app_recv_dir.join("from-cli.txt")).unwrap(),
        b"payload sent by cli with code"
    );

    // 4. Wrong code refusal (same rendezvous words, wrong password words -> WrongCode).
    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (s_fin_tx, s_fin_rx) = mpsc::channel();
    let _bad_sender = toolbox.start(
        Request::SendWithCode {
            path: app_src.clone(),
        },
        move |event| match event {
            Event::Code(code) => {
                let _ = code_tx.send(code);
            }
            Event::Finished(res) => {
                let _ = s_fin_tx.send(res);
            }
            _ => {}
        },
    );
    let real_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let words = real_code.words();
    let flip = |w: &str| if w == "abacus" { "abdomen" } else { "abacus" };
    let wrong_code = Code::parse(&format!(
        "{}-{}-{}-{}-{}-{}",
        words[0],
        words[1],
        words[2],
        flip(words[3]),
        flip(words[4]),
        flip(words[5])
    ))
    .unwrap();
    let wrong_dir = work.path().join("wrong-out");
    std::fs::create_dir(&wrong_dir).unwrap();
    let (r_fin_tx, r_fin_rx) = mpsc::channel();
    let _bad_receiver = toolbox.start(
        Request::ReceiveWithCode {
            code: wrong_code.clone(),
            folder: wrong_dir.clone(),
        },
        move |event| {
            if let Event::Finished(res) = event {
                let _ = r_fin_tx.send(res);
            }
        },
    );
    assert_eq!(
        r_fin_rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap_err()
            .kind,
        FailureKind::WrongCode
    );
    assert_eq!(
        s_fin_rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap_err()
            .kind,
        FailureKind::WrongCode
    );

    // 5. CLI `--no-verify` -> no transfer (Security Rule 2). The CLI created the code
    //    and refuses first, without saying why: the App cannot blame `--no-verify`.
    let mut noverify_cli = cli(&["send", cli_src.to_str().unwrap(), "--no-verify"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(noverify_cli.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let noverify_code = Code::parse(line.trim()).unwrap();
    let (nv_fin_tx, nv_fin_rx) = mpsc::channel();
    let _nv_receiver = toolbox.start(
        Request::ReceiveWithCode {
            code: noverify_code.clone(),
            folder: wrong_dir.clone(),
        },
        move |event| {
            if let Event::Finished(res) = event {
                let _ = nv_fin_tx.send(res);
            }
        },
    );
    assert_eq!(
        nv_fin_rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap_err()
            .kind,
        FailureKind::CodeMismatch
    );
    let _ = noverify_cli.kill();
    let _ = noverify_cli.wait();

    //    The App created the code: it sees the CLI skip the number.
    let skipped = Running::start(
        &toolbox,
        Request::SendWithCode {
            path: cli_src.clone(),
        },
    );
    let skipped_code = skipped.code();
    let skipping = cli(&[
        "receive",
        &format!("code:{}", skipped_code.as_str()),
        "--no-verify",
        "--output",
        wrong_dir.to_str().unwrap(),
    ])
    .output()
    .unwrap();
    assert!(!skipping.status.success());
    assert_eq!(skipped.failure(), FailureKind::NumberSkipped);

    // Ensure no codes from steps 1-5 leaked BEFORE dropping this Toolbox instance.
    let logs_1_5 = toolbox.recent_logs().join("\n");
    for code in [
        &cli_pair_code,
        &send_code,
        &cli_send_code,
        &real_code,
        &wrong_code,
        &noverify_code,
        &skipped_code,
    ] {
        assert!(!logs_1_5.contains(code.as_str()), "code leaked: {logs_1_5}");
    }

    // 6. Stop midway and discard partial data via `Toolbox::discard`.
    drop(toolbox);
    drop(rt);
    let big_src = work.path().join("discard-me.bin");
    let big_data: Vec<u8> = (0..(4 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&big_src, &big_data).unwrap();
    let discard_dir = work.path().join("discard-out");
    std::fs::create_dir(&discard_dir).unwrap();

    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::set_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS", "5") };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();

    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (s_num_tx, s_num_rx) = mpsc::channel();
    let sender_job = toolbox.start(
        Request::SendWithCode { path: big_src },
        move |event| match event {
            Event::Code(code) => {
                let _ = code_tx.send(code);
            }
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = s_num_tx.send((mine, reply));
            }
            _ => {}
        },
    );
    let discard_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let (r_num_tx, r_num_rx) = mpsc::channel();
    let (prog_tx, prog_rx) = mpsc::channel::<u64>();
    let (r_fin_tx, r_fin_rx) = mpsc::channel();
    let recv_job = toolbox.start(
        Request::ReceiveWithCode {
            code: discard_code.clone(),
            folder: discard_dir.clone(),
        },
        move |event| match event {
            Event::Ask(Question::Number { mine, reply, .. }) => {
                let _ = r_num_tx.send((mine, reply));
            }
            Event::Progress { done, .. } if done > 0 => {
                let _ = prog_tx.send(done);
            }
            Event::Finished(res) => {
                let _ = r_fin_tx.send(res);
            }
            _ => {}
        },
    );
    let (s_mine, s_reply) = s_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let (r_mine, r_reply) = r_num_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    s_reply.answer(r_mine);
    r_reply.answer(s_mine);

    assert!(prog_rx.recv_timeout(Duration::from_secs(15)).unwrap() > 0);
    recv_job.stop();
    let stopped = r_fin_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(matches!(
        stopped.unwrap_err().kind,
        FailureKind::Stopped { kept: Some(k) } if k > 0
    ));
    assert_eq!(partial_dirs(&discard_dir).len(), 1);
    assert!(!discard_dir.join("discard-me.bin").exists());

    rt.block_on(toolbox.discard(&discard_code, &discard_dir))
        .unwrap();
    assert!(partial_dirs(&discard_dir).is_empty());
    assert!(!discard_dir.join("discard-me.bin").exists());
    sender_job.stop();

    // Ensure no codes leaked in captured logs.
    let logs = toolbox.recent_logs().join("\n");
    for code in [
        &cli_pair_code,
        &send_code,
        &cli_send_code,
        &real_code,
        &wrong_code,
        &noverify_code,
        &discard_code,
    ] {
        assert!(!logs.contains(code.as_str()), "code leaked: {logs}");
    }

    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe {
        std::env::remove_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS");
        std::env::remove_var("IROH_TOOLBOX_HOME");
    }
}

/// Tests RelayCheck, PingServe/PingConnect, and BenchServe/BenchConnect between
/// `Toolbox` and the real CLI binary over a local loopback relay.
#[cfg(unix)]
#[test]
#[ignore = "requires an official iroh-relay binary and Unix PTYs"]
fn app_and_cli_diagnostics_relay_ping_and_bench() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let token = "diag-secret-token-424242";
    let relay = LocalRelay::start(Some(token));
    let work = tempfile::tempdir().unwrap();
    let app_home = work.path().join("app-home");
    let cli_home = work.path().join("cli-home");
    std::fs::create_dir_all(&app_home).unwrap();
    std::fs::create_dir_all(&cli_home).unwrap();
    let cfg = relay.write_config(work.path());

    // SAFETY: serialized by SERIAL with no runtime threads alive yet.
    unsafe { std::env::set_var("IROH_TOOLBOX_HOME", &app_home) };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();

    // 1. RelayCheck succeeds, reports custom relay URL, and never leaks the shared token.
    let (rc_tx, rc_rx) = mpsc::channel();
    let _rc_job = toolbox.start(Request::RelayCheck, move |event| {
        if let Event::Finished(res) = event {
            let _ = rc_tx.send(res);
        }
    });
    match rc_rx
        .recv_timeout(Duration::from_secs(15))
        .unwrap()
        .unwrap()
    {
        Outcome::RelayChecked(info) => {
            assert!(info.custom);
            assert!(info.relay.starts_with(&relay.url));
            assert!(!info.relay.contains(token));
            assert!(info.registration_ms >= 0.0);
        }
        other => panic!("expected RelayChecked, got {other:?}"),
    }

    // Initialize and pair app-diag <-> cli-diag.
    rt.block_on(toolbox.rename_machine("app-diag".into()))
        .unwrap();
    let _ = rt.block_on(toolbox.machine()).unwrap();

    let cli = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"));
        cmd.env("IROH_TOOLBOX_HOME", &cli_home)
            .args(["--config", cfg.to_str().unwrap()])
            .args(args);
        cmd
    };
    assert!(
        cli(&["id", "rename", "cli-diag"])
            .status()
            .unwrap()
            .success()
    );
    assert!(cli(&["id"]).status().unwrap().success());

    let (code_tx, code_rx) = mpsc::channel::<Code>();
    let (num_tx, num_rx) = mpsc::channel();
    let (fin_tx, fin_rx) = mpsc::channel();
    let _pair_job = toolbox.start(Request::Pair { code: None }, move |event| match event {
        Event::Code(code) => {
            let _ = code_tx.send(code);
        }
        Event::Ask(Question::Number { mine, reply, .. }) => {
            let _ = num_tx.send((mine, reply));
        }
        Event::Finished(res) => {
            let _ = fin_tx.send(res);
        }
        _ => {}
    });
    let pair_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let py_pair_join = r#"
import os, pty, re, select, subprocess, sys, time
code, app_num_file, cli_num_file = sys.argv[1], sys.argv[2], sys.argv[3]
cmd = sys.argv[4:]
master, slave = pty.openpty()
proc = subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave, close_fds=True)
os.close(slave)
buf = ""
sent_code = wrote_num = sent_num = False
deadline = time.time() + 30
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk.decode("utf-8", "replace")
    if not sent_code and "Code:" in buf:
        os.write(master, (code + "\n").encode())
        sent_code = True
    if not wrote_num:
        m = re.search(r"Your confirmation number:\s*([0-9]{3} [0-9]{3})", buf)
        if m:
            with open(cli_num_file, "w") as f:
                f.write(m.group(1))
            wrote_num = True
    if wrote_num and not sent_num and os.path.exists(app_num_file):
        with open(app_num_file) as f:
            app_num = f.read().strip()
        if app_num and "Their confirmation number" in buf:
            os.write(master, (app_num + "\n").encode())
            sent_num = True
    if proc.poll() is not None:
        break
rc = proc.wait(timeout=10)
os.close(master)
if rc != 0:
    sys.stderr.write(buf)
sys.exit(rc)
"#;
    let app_num_file = work.path().join("diag-app.num");
    let cli_num_file = work.path().join("diag-cli.num");
    let py = Command::new("python3")
        .args(["-c", py_pair_join])
        .arg(pair_code.as_str())
        .arg(&app_num_file)
        .arg(&cli_num_file)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args(["--config", cfg.to_str().unwrap(), "pair", "code:"])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (app_mine, app_reply) = num_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&app_num_file, &app_mine).unwrap();
    let start = Instant::now();
    let cli_mine = loop {
        if let Ok(text) = std::fs::read_to_string(&cli_num_file)
            && !text.trim().is_empty()
        {
            break text.trim().to_owned();
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(40));
    };
    app_reply.answer(cli_mine);
    fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(py.wait_with_output().unwrap().status.success());

    // 2. App PingServe -> CLI `ping connect peer:app-diag --count 2`.
    let (ready_tx, ready_rx) = mpsc::channel();
    let (ps_fin_tx, ps_fin_rx) = mpsc::channel();
    let ping_server = toolbox.start(Request::PingServe, move |event| match event {
        Event::Step(Step::WaitingForPeer) => {
            let _ = ready_tx.send(());
        }
        Event::Finished(res) => {
            let _ = ps_fin_tx.send(res);
        }
        _ => {}
    });
    ready_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let ping_out = cli(&["ping", "connect", "peer:app-diag", "--count", "2"])
        .output()
        .unwrap();
    assert!(
        ping_out.status.success(),
        "cli ping connect failed: {}",
        String::from_utf8_lossy(&ping_out.stderr)
    );
    let ping_stdout = String::from_utf8_lossy(&ping_out.stdout);
    assert!(ping_stdout.contains("seq=1") && ping_stdout.contains("seq=2"));
    ping_server.stop();
    assert_eq!(
        ps_fin_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap(),
        Outcome::PingStopped
    );

    // 3. CLI `ping serve --peers-only` -> App PingConnect.
    let mut cli_ping_srv = cli(&["ping", "serve", "--peers-only"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (srv_ready_tx, srv_ready_rx) = mpsc::channel();
    let stderr = cli_ping_srv.stderr.take().unwrap();
    let ping_reader = thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("ping connect") {
                let _ = srv_ready_tx.send(());
            }
        }
    });
    srv_ready_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let (sample_tx, sample_rx) = mpsc::channel();
    let (pc_fin_tx, pc_fin_rx) = mpsc::channel();
    let _pc_job = toolbox.start(
        Request::PingConnect {
            peer: "cli-diag".into(),
            count: 3,
        },
        move |event| match event {
            Event::Diagnostic(DiagnosticEvent::PingSample(s)) => {
                let _ = sample_tx.send(s);
            }
            Event::Finished(res) => {
                let _ = pc_fin_tx.send(res);
            }
            _ => {}
        },
    );
    match pc_fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap()
    {
        Outcome::PingDone { peer, samples } => {
            assert_eq!(peer, "cli-diag");
            assert_eq!(samples.len(), 3);
        }
        other => panic!("expected PingDone, got {other:?}"),
    }
    assert_eq!(sample_rx.try_iter().count(), 3);
    let _ = cli_ping_srv.kill();
    let _ = cli_ping_srv.wait();
    let _ = ping_reader.join();

    // 4. App BenchServe -> CLI `bench connect peer:app-diag --bytes 1MiB --direction both`
    //    AND CLI `bench serve --peers-only` -> App BenchConnect.
    let (b_ready_tx, b_ready_rx) = mpsc::channel();
    let (bs_fin_tx, bs_fin_rx) = mpsc::channel();
    let bench_server = toolbox.start(Request::BenchServe, move |event| match event {
        Event::Step(Step::WaitingForPeer) => {
            let _ = b_ready_tx.send(());
        }
        Event::Finished(res) => {
            let _ = bs_fin_tx.send(res);
        }
        _ => {}
    });
    b_ready_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let bench_out = cli(&[
        "bench",
        "connect",
        "peer:app-diag",
        "--bytes",
        "1MiB",
        "--direction",
        "both",
    ])
    .output()
    .unwrap();
    assert!(
        bench_out.status.success(),
        "cli bench connect failed: {}",
        String::from_utf8_lossy(&bench_out.stderr)
    );
    let bench_stdout = String::from_utf8_lossy(&bench_out.stdout);
    assert!(bench_stdout.contains("upload:") && bench_stdout.contains("download:"));
    bench_server.stop();
    assert_eq!(
        bs_fin_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap(),
        Outcome::BenchStopped
    );

    let mut cli_bench_srv = cli(&["bench", "serve", "--peers-only"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (bsrv_ready_tx, bsrv_ready_rx) = mpsc::channel();
    let bstderr = cli_bench_srv.stderr.take().unwrap();
    let bench_reader = thread::spawn(move || {
        for line in BufReader::new(bstderr).lines().map_while(Result::ok) {
            if line.contains("bench connect") {
                let _ = bsrv_ready_tx.send(());
            }
        }
    });
    bsrv_ready_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let (phase_tx, phase_rx) = mpsc::channel();
    let (bc_fin_tx, bc_fin_rx) = mpsc::channel();
    let _bc_job = toolbox.start(
        Request::BenchConnect {
            peer: "cli-diag".into(),
            direction: BenchDirection::Both,
            size: 1024 * 1024,
        },
        move |event| match event {
            Event::Diagnostic(DiagnosticEvent::BenchPhase { direction, .. }) => {
                let _ = phase_tx.send(direction);
            }
            Event::Finished(res) => {
                let _ = bc_fin_tx.send(res);
            }
            _ => {}
        },
    );
    match bc_fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap()
    {
        Outcome::BenchDone { peer, results } => {
            assert_eq!(peer, "cli-diag");
            assert_eq!(results.len(), 2);
            assert_eq!(results[0].direction, BenchDirection::Upload);
            assert_eq!(results[1].direction, BenchDirection::Download);
            assert!(results[0].mbps > 0.0 && results[1].mbps > 0.0);
        }
        other => panic!("expected BenchDone, got {other:?}"),
    }
    assert!(phase_rx.try_iter().count() >= 2);
    let _ = cli_bench_srv.kill();
    let _ = cli_bench_srv.wait();
    let _ = bench_reader.join();

    let logs = toolbox.recent_logs().join("\n");
    assert!(!logs.contains(token), "relay token leaked in logs: {logs}");
    assert!(
        !logs.contains(pair_code.as_str()),
        "pair code leaked in logs: {logs}"
    );
    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::remove_var("IROH_TOOLBOX_HOME") };
}

#[cfg(unix)]
#[test]
#[ignore = "requires an official iroh-relay binary; run with IROH_TEST_RELAY_BINARY"]
fn app_and_cli_chat_code_and_peer_with_file_offers() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let work = tempfile::tempdir().unwrap();
    let app_home = work.path().join("app-home");
    let cli_home = work.path().join("cli-home");
    let token = "tok-chat-secret-77";
    let relay = LocalRelay::start(Some(token));
    let cfg = relay.write_config(work.path());

    // SAFETY: serialized by SERIAL before opening runtime.
    unsafe { std::env::set_var("IROH_TOOLBOX_HOME", &app_home) };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();
    rt.block_on(toolbox.rename_machine("app-chat".into()))
        .unwrap();
    let _ = rt.block_on(toolbox.machine()).unwrap();

    let cli = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"));
        cmd.arg("--config")
            .arg(&cfg)
            .args(args)
            .env("IROH_TOOLBOX_HOME", &cli_home);
        cmd
    };
    assert!(
        cli(&["id", "rename", "cli-chat"])
            .status()
            .unwrap()
            .success()
    );
    assert!(cli(&["id"]).status().unwrap().success());

    // 1. Code chat: App ChatServe (code + mandatory 6-digit number) <-> CLI `chat connect code:`.
    let (code_tx, code_rx) = mpsc::channel();
    let (num_tx, num_rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    let (msg_tx, msg_rx) = mpsc::channel();
    let (ack_tx, ack_rx) = mpsc::channel();
    let (fin_tx, fin_rx) = mpsc::channel();
    let chat_code_job =
        toolbox.start(
            Request::ChatServe { peers_only: false },
            move |event| match event {
                Event::Code(code) => {
                    let _ = code_tx.send(code);
                }
                Event::Ask(Question::Number { mine, reply, .. }) => {
                    let _ = num_tx.send((mine, reply));
                }
                Event::Chat(ChatEvent::Ready { admission }) => {
                    let _ = ready_tx.send(admission);
                }
                Event::Chat(ChatEvent::Message {
                    text,
                    incoming: true,
                    ..
                }) => {
                    let _ = msg_tx.send(text);
                }
                Event::Chat(ChatEvent::MessageAcked { seq }) => {
                    let _ = ack_tx.send(seq);
                }
                Event::Finished(res) => {
                    let _ = fin_tx.send(res);
                }
                _ => {}
            },
        );
    let chat_code = code_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let py_chat_code = r#"
import os, pty, re, select, subprocess, sys, time
code, app_num_file, cli_num_file = sys.argv[1], sys.argv[2], sys.argv[3]
cmd = sys.argv[4:]
master, slave = pty.openpty()
proc = subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave, close_fds=True)
os.close(slave)
buf = ""
sent_code = wrote_num = sent_num = sent_hello = sent_quit = False
deadline = time.time() + 35
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk.decode("utf-8", "replace")
    if not sent_code and "Code:" in buf:
        os.write(master, (code + "\n").encode())
        sent_code = True
    if not wrote_num:
        m = re.search(r"Your confirmation number:\s*([0-9]{3} [0-9]{3})", buf)
        if m:
            with open(cli_num_file, "w") as f:
                f.write(m.group(1))
            wrote_num = True
    if wrote_num and not sent_num and os.path.exists(app_num_file):
        with open(app_num_file) as f:
            app_num = f.read().strip()
        if app_num and "Their confirmation number" in buf:
            os.write(master, (app_num + "\n").encode())
            sent_num = True
    if sent_num and not sent_hello and "you>" in buf:
        os.write(master, b"hello from cli code chat\r")
        sent_hello = True
    if sent_hello and not sent_quit and "secret-app-reply-code" in buf:
        os.write(master, b"/quit\r")
        sent_quit = True
    if proc.poll() is not None:
        break
rc = proc.wait(timeout=10)
os.close(master)
if rc != 0:
    sys.stderr.write(buf)
sys.exit(rc)
"#;
    let app_num_file = work.path().join("chat-app.num");
    let cli_num_file = work.path().join("chat-cli.num");
    let py = Command::new("python3")
        .args(["-c", py_chat_code])
        .arg(chat_code.as_str())
        .arg(&app_num_file)
        .arg(&cli_num_file)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "chat",
            "connect",
            "code:",
        ])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let (app_mine, app_reply) = num_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&app_num_file, &app_mine).unwrap();
    let start = Instant::now();
    let cli_mine = loop {
        if let Ok(text) = std::fs::read_to_string(&cli_num_file)
            && !text.trim().is_empty()
        {
            break text.trim().to_owned();
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(40));
    };
    app_reply.answer(cli_mine);

    assert_eq!(
        ready_rx.recv_timeout(Duration::from_secs(20)).unwrap(),
        ChatAdmission::Code
    );
    assert_eq!(
        msg_rx.recv_timeout(Duration::from_secs(15)).unwrap(),
        "hello from cli code chat"
    );
    assert!(chat_code_job.send_chat(ChatCommand::SendText("secret-app-reply-code".into())));
    assert_eq!(ack_rx.recv_timeout(Duration::from_secs(15)).unwrap(), 1);
    assert_eq!(
        fin_rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap(),
        Outcome::ChatEnded {
            peer_left: true,
            undelivered: 0
        }
    );
    assert!(py.wait_with_output().unwrap().status.success());

    // 2. Pair App <-> CLI, then CLI `chat serve --peers-only` <-> App ChatConnectPeer
    //    with bidirectional text, outgoing file offer, incoming file offer + Replace confirmation, and clean Quit.
    let (pcode_tx, pcode_rx) = mpsc::channel();
    let (pnum_tx, pnum_rx) = mpsc::channel();
    let (pfin_tx, pfin_rx) = mpsc::channel();
    let _pair_job = toolbox.start(Request::Pair { code: None }, move |event| match event {
        Event::Code(code) => {
            let _ = pcode_tx.send(code);
        }
        Event::Ask(Question::Number { mine, reply, .. }) => {
            let _ = pnum_tx.send((mine, reply));
        }
        Event::Finished(res) => {
            let _ = pfin_tx.send(res);
        }
        _ => {}
    });
    let pair_code = pcode_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let py_pair_join = r#"
import os, pty, re, select, subprocess, sys, time
code, app_num_file, cli_num_file = sys.argv[1], sys.argv[2], sys.argv[3]
cmd = sys.argv[4:]
master, slave = pty.openpty()
proc = subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave, close_fds=True)
os.close(slave)
buf = ""
sent_code = wrote_num = sent_num = False
deadline = time.time() + 30
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk.decode("utf-8", "replace")
    if not sent_code and "Code:" in buf:
        os.write(master, (code + "\n").encode())
        sent_code = True
    if not wrote_num:
        m = re.search(r"Your confirmation number:\s*([0-9]{3} [0-9]{3})", buf)
        if m:
            with open(cli_num_file, "w") as f:
                f.write(m.group(1))
            wrote_num = True
    if wrote_num and not sent_num and os.path.exists(app_num_file):
        with open(app_num_file) as f:
            app_num = f.read().strip()
        if app_num and "Their confirmation number" in buf:
            os.write(master, (app_num + "\n").encode())
            sent_num = True
    if proc.poll() is not None:
        break
rc = proc.wait(timeout=10)
os.close(master)
if rc != 0:
    sys.stderr.write(buf)
sys.exit(rc)
"#;
    let p_app_num = work.path().join("p-app.num");
    let p_cli_num = work.path().join("p-cli.num");
    let py_pair = Command::new("python3")
        .args(["-c", py_pair_join])
        .arg(pair_code.as_str())
        .arg(&p_app_num)
        .arg(&p_cli_num)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args(["--config", cfg.to_str().unwrap(), "pair", "code:"])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (p_mine, p_reply) = pnum_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&p_app_num, &p_mine).unwrap();
    let start = Instant::now();
    let p_cli_mine = loop {
        if let Ok(text) = std::fs::read_to_string(&p_cli_num)
            && !text.trim().is_empty()
        {
            break text.trim().to_owned();
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(40));
    };
    p_reply.answer(p_cli_mine);
    pfin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(py_pair.wait_with_output().unwrap().status.success());

    // Prepare files for bidirectional offers (including a pre-existing file to trigger Question::Replace).
    let app_offer_file = work.path().join("from-app.txt");
    std::fs::write(&app_offer_file, b"payload sent from desktop chat").unwrap();
    let cli_recv_dir = work.path().join("cli-recv");
    std::fs::create_dir_all(&cli_recv_dir).unwrap();

    let cli_offer_file = work.path().join("from-cli.txt");
    std::fs::write(&cli_offer_file, b"updated payload from cli chat").unwrap();
    let app_recv_dir = work.path().join("app-recv");
    std::fs::create_dir_all(&app_recv_dir).unwrap();
    std::fs::write(app_recv_dir.join("from-cli.txt"), b"stale version").unwrap();

    // Start CLI `chat serve --peers-only` with piped stdin/stdout/stderr (plain lines mode).
    let mut cli_srv = cli(&["chat", "serve", "--peers-only"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut cli_in = cli_srv.stdin.take().unwrap();
    let cli_out = cli_srv.stdout.take().unwrap();
    let cli_err = cli_srv.stderr.take().unwrap();

    let (srv_ready_tx, srv_ready_rx) = mpsc::channel();
    let (cli_offered_tx, cli_offered_rx) = mpsc::channel();
    let (cli_received_tx, cli_received_rx) = mpsc::channel();
    let err_reader = thread::spawn(move || {
        for line in BufReader::new(cli_err).lines().map_while(Result::ok) {
            if line.contains("chat connect") {
                let _ = srv_ready_tx.send(());
            }
            if line.contains("offers from-app.txt") {
                let _ = cli_offered_tx.send(());
            }
            if line.contains("confirms: file received") {
                let _ = cli_received_tx.send(());
            }
        }
    });
    let (cli_said_tx, cli_said_rx) = mpsc::channel();
    let out_reader = thread::spawn(move || {
        for line in BufReader::new(cli_out).lines().map_while(Result::ok) {
            let _ = cli_said_tx.send(line);
        }
    });
    srv_ready_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let (pready_tx, pready_rx) = mpsc::channel();
    let (pmsg_tx, pmsg_rx) = mpsc::channel();
    let (poffer_tx, poffer_rx) = mpsc::channel();
    let (pstatus_tx, pstatus_rx) = mpsc::channel();
    let (preplace_tx, preplace_rx) = mpsc::channel();
    let (pchat_fin_tx, pchat_fin_rx) = mpsc::channel();

    let peer_chat_job = toolbox.start(
        Request::ChatConnectPeer {
            peer: "cli-chat".into(),
        },
        move |event| match event {
            Event::Chat(ChatEvent::Ready { admission }) => {
                let _ = pready_tx.send(admission);
            }
            Event::Chat(ChatEvent::Message {
                text,
                incoming: true,
                ..
            }) => {
                let _ = pmsg_tx.send(text);
            }
            Event::Chat(ChatEvent::Offer(offer)) => {
                let _ = poffer_tx.send(offer);
            }
            Event::Chat(ChatEvent::OfferStatus {
                id,
                outgoing,
                status,
            }) => {
                let _ = pstatus_tx.send((id, outgoing, status));
            }
            Event::Ask(Question::Replace {
                replaced, reply, ..
            }) => {
                let _ = preplace_tx.send((replaced, reply));
            }
            Event::Finished(res) => {
                let _ = pchat_fin_tx.send(res);
            }
            _ => {}
        },
    );

    assert_eq!(
        pready_rx.recv_timeout(Duration::from_secs(20)).unwrap(),
        ChatAdmission::PairedMachine {
            peer: "cli-chat".into()
        }
    );

    // Bidirectional text (including multi-line from App and control chars from CLI).
    assert!(peer_chat_job.send_chat(ChatCommand::SendText(
        "secret-line-one\nsecret-line-two".into()
    )));
    let line1 = cli_said_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let line2 = cli_said_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    assert!(line1.contains("secret-line-one"), "got {line1}");
    assert!(line2.contains("secret-line-two"), "got {line2}");

    use std::io::Write as _;
    writeln!(cli_in, "cli-msg-\x1b[31m-ok").unwrap();
    cli_in.flush().unwrap();
    let got_cli = pmsg_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    assert_eq!(got_cli, "cli-msg-\\u{1b}[31m-ok");

    // Outgoing file offer from App -> CLI `/receive`.
    assert!(peer_chat_job.send_chat(ChatCommand::SendOffer(app_offer_file)));
    cli_offered_rx
        .recv_timeout(Duration::from_secs(15))
        .unwrap();
    writeln!(cli_in, "/receive \"{}\"", cli_recv_dir.display()).unwrap();
    cli_in.flush().unwrap();
    let start = Instant::now();
    loop {
        let (_, outgoing, status) = pstatus_rx.recv_timeout(Duration::from_secs(15)).unwrap();
        if outgoing && matches!(status, ChatOfferStatus::Completed { .. }) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
    }
    assert_eq!(
        std::fs::read(cli_recv_dir.join("from-app.txt")).unwrap(),
        b"payload sent from desktop chat"
    );

    // Incoming file offer from CLI `/send` -> App AcceptOffer + Question::Replace confirmation.
    writeln!(cli_in, "/send \"{}\"", cli_offer_file.display()).unwrap();
    cli_in.flush().unwrap();
    let incoming_offer = loop {
        let offer = poffer_rx.recv_timeout(Duration::from_secs(15)).unwrap();
        if !offer.outgoing {
            break offer;
        }
    };
    assert_eq!(incoming_offer.name, "from-cli.txt");
    assert!(peer_chat_job.send_chat(ChatCommand::AcceptOffer {
        id: incoming_offer.id,
        folder: app_recv_dir.clone(),
    }));
    let (replaced, rep_reply) = preplace_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    assert_eq!(replaced, vec![PathBuf::from("from-cli.txt")]);
    rep_reply.answer(true);
    let received_path = loop {
        let (id, outgoing, status) = pstatus_rx.recv_timeout(Duration::from_secs(15)).unwrap();
        if !outgoing
            && id == incoming_offer.id
            && let ChatOfferStatus::Completed { path, .. } = status
        {
            break path.expect("published path");
        }
    };
    assert_eq!(received_path, app_recv_dir.join("from-cli.txt"));
    assert_eq!(
        std::fs::read(&received_path).unwrap(),
        b"updated payload from cli chat"
    );
    cli_received_rx
        .recv_timeout(Duration::from_secs(15))
        .unwrap();

    // Clean Quit from App ends both sides promptly.
    assert!(peer_chat_job.send_chat(ChatCommand::Quit));
    assert_eq!(
        pchat_fin_rx
            .recv_timeout(Duration::from_secs(15))
            .unwrap()
            .unwrap(),
        Outcome::ChatEnded {
            peer_left: false,
            undelivered: 0
        }
    );
    assert!(cli_srv.wait().unwrap().success());
    let _ = err_reader.join();
    let _ = out_reader.join();

    // Verify no secrets AND no chat message text ever leaked into captured logs.
    let logs = toolbox.recent_logs().join("\n");
    for secret in [
        token,
        chat_code.as_str(),
        pair_code.as_str(),
        "secret-app-reply-code",
        "secret-line-one",
        "cli-msg-",
    ] {
        assert!(
            !logs.contains(secret),
            "sensitive value {secret:?} leaked into logs: {logs}"
        );
    }

    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::remove_var("IROH_TOOLBOX_HOME") };
}

#[cfg(unix)]
#[test]
#[ignore = "requires an official iroh-relay binary; run with IROH_TEST_RELAY_BINARY"]
fn app_and_cli_peer_sharing_offer_and_receive() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let work = tempfile::tempdir().unwrap();
    let app_home = work.path().join("app-home");
    let cli_home = work.path().join("cli-home");
    let token = "tok-share-secret-88";
    let relay = LocalRelay::start(Some(token));
    let cfg = relay.write_config(work.path());

    // SAFETY: serialized by SERIAL before opening runtime.
    unsafe { std::env::set_var("IROH_TOOLBOX_HOME", &app_home) };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();
    rt.block_on(toolbox.rename_machine("app-share".into()))
        .unwrap();
    let _ = rt.block_on(toolbox.machine()).unwrap();

    let cli = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"));
        cmd.arg("--config")
            .arg(&cfg)
            .args(args)
            .env("IROH_TOOLBOX_HOME", &cli_home);
        cmd
    };
    assert!(
        cli(&["id", "rename", "cli-share"])
            .status()
            .unwrap()
            .success()
    );
    assert!(cli(&["id"]).status().unwrap().success());

    // 1. Pair App <-> CLI.
    let (pcode_tx, pcode_rx) = mpsc::channel();
    let (pnum_tx, pnum_rx) = mpsc::channel();
    let (pfin_tx, pfin_rx) = mpsc::channel();
    let _pair_job = toolbox.start(Request::Pair { code: None }, move |event| match event {
        Event::Code(code) => {
            let _ = pcode_tx.send(code);
        }
        Event::Ask(Question::Number { mine, reply, .. }) => {
            let _ = pnum_tx.send((mine, reply));
        }
        Event::Finished(res) => {
            let _ = pfin_tx.send(res);
        }
        _ => {}
    });
    let pair_code = pcode_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let py_pair_join = r#"
import os, pty, re, select, subprocess, sys, time
code, app_num_file, cli_num_file = sys.argv[1], sys.argv[2], sys.argv[3]
cmd = sys.argv[4:]
master, slave = pty.openpty()
proc = subprocess.Popen(cmd, stdin=slave, stdout=slave, stderr=slave, close_fds=True)
os.close(slave)
buf = ""
sent_code = wrote_num = sent_num = False
deadline = time.time() + 30
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk.decode("utf-8", "replace")
    if not sent_code and "Code:" in buf:
        os.write(master, (code + "\n").encode())
        sent_code = True
    if not wrote_num:
        m = re.search(r"Your confirmation number:\s*([0-9]{3} [0-9]{3})", buf)
        if m:
            with open(cli_num_file, "w") as f:
                f.write(m.group(1))
            wrote_num = True
    if wrote_num and not sent_num and os.path.exists(app_num_file):
        with open(app_num_file) as f:
            app_num = f.read().strip()
        if app_num and "Their confirmation number" in buf:
            os.write(master, (app_num + "\n").encode())
            sent_num = True
    if proc.poll() is not None:
        break
rc = proc.wait(timeout=10)
os.close(master)
if rc != 0:
    sys.stderr.write(buf)
sys.exit(rc)
"#;
    let app_num = work.path().join("share-app.num");
    let cli_num = work.path().join("share-cli.num");
    let py_pair = Command::new("python3")
        .args(["-c", py_pair_join])
        .arg(pair_code.as_str())
        .arg(&app_num)
        .arg(&cli_num)
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args(["--config", cfg.to_str().unwrap(), "pair", "code:"])
        .env("IROH_TOOLBOX_HOME", &cli_home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (mine, reply) = pnum_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    std::fs::write(&app_num, &mine).unwrap();
    let start = Instant::now();
    let cli_mine = loop {
        if let Ok(text) = std::fs::read_to_string(&cli_num)
            && !text.trim().is_empty()
        {
            break text.trim().to_owned();
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(40));
    };
    reply.answer(cli_mine);
    pfin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(py_pair.wait_with_output().unwrap().status.success());

    // 2. App OfferToPeers (share: false) -> CLI `receive peer:app-share`.
    let app_file = work.path().join("shared-from-app.txt");
    std::fs::write(&app_file, b"peer-only payload from desktop").unwrap();
    let cli_out_dir = work.path().join("cli-fetch");
    std::fs::create_dir_all(&cli_out_dir).unwrap();

    let (ready_tx, ready_rx) = mpsc::channel();
    let (offer_fin_tx, offer_fin_rx) = mpsc::channel();
    let _offer_job = toolbox.start(
        Request::OfferToPeers {
            path: app_file.clone(),
            share: false,
        },
        move |event| match event {
            Event::Step(Step::WaitingForPeer) => {
                let _ = ready_tx.send(());
            }
            Event::Finished(res) => {
                let _ = offer_fin_tx.send(res);
            }
            _ => {}
        },
    );
    ready_rx.recv_timeout(Duration::from_secs(15)).unwrap();

    let recv_status = cli(&[
        "receive",
        "peer:app-share",
        "--output",
        cli_out_dir.to_str().unwrap(),
    ])
    .output()
    .unwrap();
    assert!(
        recv_status.status.success(),
        "cli receive peer:app-share failed: {}",
        String::from_utf8_lossy(&recv_status.stderr)
    );
    assert_eq!(
        std::fs::read(cli_out_dir.join("shared-from-app.txt")).unwrap(),
        b"peer-only payload from desktop"
    );
    match offer_fin_rx
        .recv_timeout(Duration::from_secs(15))
        .unwrap()
        .unwrap()
    {
        Outcome::OfferedToPeer {
            peer,
            name,
            identical,
            share,
            ..
        } => {
            assert_eq!(peer.as_deref(), Some("cli-share"));
            assert_eq!(name, "shared-from-app.txt");
            assert!(!identical);
            assert!(!share);
        }
        other => panic!("expected OfferedToPeer, got {other:?}"),
    }

    // 3. CLI `send PATH --peers-only --share` -> App ReceiveFromPeer with Question::Replace confirmation.
    let cli_file = work.path().join("shared-from-cli.txt");
    std::fs::write(&cli_file, b"fresh version from cli share").unwrap();
    let app_out_dir = work.path().join("app-fetch");
    std::fs::create_dir_all(&app_out_dir).unwrap();
    std::fs::write(app_out_dir.join("shared-from-cli.txt"), b"old version").unwrap();

    let mut cli_share = cli(&[
        "send",
        cli_file.to_str().unwrap(),
        "--peers-only",
        "--share",
    ])
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    let cli_share_err = cli_share.stderr.take().unwrap();
    let (share_ready_tx, share_ready_rx) = mpsc::channel();
    let err_reader = thread::spawn(move || {
        for line in BufReader::new(cli_share_err).lines().map_while(Result::ok) {
            if line.contains("Sharing shared-from-cli.txt") {
                let _ = share_ready_tx.send(());
            }
        }
    });
    share_ready_rx
        .recv_timeout(Duration::from_secs(15))
        .unwrap();

    let (rep_tx, rep_rx) = mpsc::channel();
    let (fetch_fin_tx, fetch_fin_rx) = mpsc::channel();
    let _fetch_job = toolbox.start(
        Request::ReceiveFromPeer {
            peer: "cli-share".into(),
            folder: app_out_dir.clone(),
        },
        move |event| match event {
            Event::Ask(Question::Replace {
                replaced, reply, ..
            }) => {
                let _ = rep_tx.send((replaced, reply));
            }
            Event::Finished(res) => {
                let _ = fetch_fin_tx.send(res);
            }
            _ => {}
        },
    );
    let (replaced, rep_reply) = rep_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(replaced, vec![PathBuf::from("shared-from-cli.txt")]);
    rep_reply.answer(true);

    match fetch_fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap()
    {
        Outcome::ReceivedFromPeer {
            peer,
            path,
            identical,
            ..
        } => {
            assert_eq!(peer, "cli-share");
            assert_eq!(path, app_out_dir.join("shared-from-cli.txt"));
            assert!(!identical);
        }
        other => panic!("expected ReceivedFromPeer, got {other:?}"),
    }
    assert_eq!(
        std::fs::read(app_out_dir.join("shared-from-cli.txt")).unwrap(),
        b"fresh version from cli share"
    );

    // Fetching a second time from the same `--share` recognizes identical files without rewriting.
    let (id_fin_tx, id_fin_rx) = mpsc::channel();
    let _fetch_id = toolbox.start(
        Request::ReceiveFromPeer {
            peer: "cli-share".into(),
            folder: app_out_dir.clone(),
        },
        move |event| {
            if let Event::Finished(res) = event {
                let _ = id_fin_tx.send(res);
            }
        },
    );
    match id_fin_rx
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap()
    {
        Outcome::ReceivedFromPeer { identical, .. } => assert!(identical),
        other => panic!("expected identical ReceivedFromPeer, got {other:?}"),
    }

    let _ = cli_share.kill();
    let _ = cli_share.wait();
    let _ = err_reader.join();

    let logs = toolbox.recent_logs().join("\n");
    assert!(!logs.contains(token), "relay token leaked: {logs}");
    assert!(
        !logs.contains(pair_code.as_str()),
        "pair code leaked: {logs}"
    );
    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::remove_var("IROH_TOOLBOX_HOME") };
}

/// Each side of a code that failed learns what the other person did, as far as
/// the other machine says it: refused names, a cancelled number, a stop at the
/// number question, and a code used for another action.
#[test]
#[ignore = "requires an official iroh-relay binary"]
fn app_code_failures_name_their_cause_on_both_sides() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let relay = LocalRelay::start(None);
    let work = tempfile::tempdir().unwrap();
    let cfg = relay.write_config(work.path());
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg), rt.handle().clone()).unwrap();
    let folder = work.path().join("received");
    std::fs::create_dir(&folder).unwrap();
    let hidden = work.path().join(".hidden.txt");
    let plain = work.path().join("plain.txt");
    for file in [&hidden, &plain] {
        std::fs::write(file, b"content").unwrap();
    }
    let transfer = |path: &Path| {
        let sender = Running::start(&toolbox, Request::SendWithCode { path: path.into() });
        let receiver = Running::start(
            &toolbox,
            Request::ReceiveWithCode {
                code: sender.code(),
                folder: folder.clone(),
            },
        );
        (sender, receiver)
    };

    let (sender, receiver) = transfer(&hidden);
    confirm_numbers(&sender, &receiver);
    assert_eq!(
        receiver.failure(),
        FailureKind::NamesRefused { hidden: true }
    );
    assert_eq!(sender.failure(), FailureKind::NotReceived);

    // The person who leaves is never told that a number was wrong, and the
    // other one does not have to answer first.
    for sender_leaves in [true, false] {
        for cancel in [true, false] {
            let (sender, receiver) = transfer(&plain);
            let (sender_question, receiver_question) = (sender.number(), receiver.number());
            let (leaving, question, other, _open) = if sender_leaves {
                (sender, sender_question.1, receiver, receiver_question.1)
            } else {
                (receiver, receiver_question.1, sender, sender_question.1)
            };
            let told = if cancel {
                question.cancel();
                FailureKind::NumberRefused
            } else {
                leaving.job.stop();
                FailureKind::OtherStopped
            };
            assert_eq!(leaving.failure(), FailureKind::Stopped { kept: None });
            assert_eq!(other.failure(), told);
        }
    }

    let sender = Running::start(
        &toolbox,
        Request::SendWithCode {
            path: plain.clone(),
        },
    );
    let chat = Running::start(
        &toolbox,
        Request::ChatConnectCode {
            code: sender.code(),
        },
    );
    assert_eq!(chat.failure(), FailureKind::CodeMismatch);
    assert_eq!(sender.failure(), FailureKind::CodeMismatch);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

/// Both sides show a connection lost during a transfer until it goes on, and a
/// reception resumed while its sender is gone can still be resumed or discarded.
#[test]
#[ignore = "requires an official iroh-relay binary"]
fn app_transfer_reports_a_lost_connection_and_keeps_its_data() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let relay = LocalRelay::start(None);
    let work = tempfile::tempdir().unwrap();
    let cfg = relay.write_config(work.path());
    let folder = work.path().join("received");
    std::fs::create_dir(&folder).unwrap();
    let source = work.path().join("big.bin");
    let data: Vec<u8> = (0..4 * 1024 * 1024u32).map(|v| (v % 251) as u8).collect();
    std::fs::write(&source, &data).unwrap();
    // SAFETY: serialized by SERIAL with no runtime threads alive. The cut happens
    // once per process: no other test of this binary may ask for one.
    unsafe {
        std::env::set_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS", "4");
        std::env::set_var("IROH_TOOLBOX_TEST_SERVE_CUT_BYTES", "1048576");
        std::env::set_var("IROH_TOOLBOX_TIMEOUT", "4");
    }
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg), rt.handle().clone()).unwrap();
    let transfer = || {
        let path = source.clone();
        let sender = Running::start(&toolbox, Request::SendWithCode { path });
        let code = sender.code();
        let receiver = Running::start(
            &toolbox,
            Request::ReceiveWithCode {
                code: code.clone(),
                folder: folder.clone(),
            },
        );
        confirm_numbers(&sender, &receiver);
        (sender, receiver, code)
    };

    let (sender, receiver, _) = transfer();
    for side in [&receiver, &sender] {
        side.step(Step::Transferring);
        side.step(Step::Reconnecting);
        // Nothing but the retry until the transfer goes on.
        let next = side.until(|event| match event {
            Event::Step(Step::Reconnecting) => None,
            other => Some(other),
        });
        assert!(
            matches!(next, Event::Step(Step::Transferring)),
            "got {next:?}"
        );
    }
    assert!(matches!(
        receiver.end().unwrap(),
        Outcome::Received { files: 1, .. }
    ));
    assert!(matches!(
        sender.end().unwrap(),
        Outcome::SentWithCode { files: 1, .. }
    ));
    assert_eq!(std::fs::read(folder.join("big.bin")).unwrap(), data);
    std::fs::remove_file(folder.join("big.bin")).unwrap();

    let (sender, receiver, code) = transfer();
    receiver.received_bytes(1024 * 1024);
    receiver.job.stop();
    assert!(matches!(
        receiver.failure(),
        FailureKind::Stopped { kept: Some(kept) } if kept > 0
    ));
    sender.job.stop();
    assert_eq!(sender.failure(), FailureKind::Stopped { kept: None });
    let resumed = Running::start(
        &toolbox,
        Request::ReceiveWithCode {
            code: code.clone(),
            folder: folder.clone(),
        },
    );
    assert!(matches!(
        resumed.failure(),
        FailureKind::Lost { kept: Some(kept) } if kept > 0
    ));
    assert_eq!(partial_dirs(&folder).len(), 1);
    rt.block_on(toolbox.discard(&code, &folder)).unwrap();
    assert!(partial_dirs(&folder).is_empty());

    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe {
        std::env::remove_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS");
        std::env::remove_var("IROH_TOOLBOX_TEST_SERVE_CUT_BYTES");
        std::env::remove_var("IROH_TOOLBOX_TIMEOUT");
    }
}

/// A chat whose code failed stays open to paired machines and can be stopped,
/// and both sides of a chat file see its progress.
#[test]
#[ignore = "requires an official iroh-relay binary"]
fn app_chat_outlives_its_code_and_shows_progress_to_the_sender() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let relay = LocalRelay::start(None);
    let work = tempfile::tempdir().unwrap();
    let cfg = relay.write_config(work.path());
    let (app_home, cli_home) = (work.path().join("app-home"), work.path().join("cli-home"));
    let folder = work.path().join("received");
    std::fs::create_dir(&folder).unwrap();
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe {
        std::env::set_var("IROH_TOOLBOX_HOME", &app_home);
        std::env::set_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS", "10");
    }
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();
    rt.block_on(toolbox.machine()).unwrap();
    let cli = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"));
        command
            .arg("--config")
            .arg(&cfg)
            .args(args)
            .env("IROH_TOOLBOX_HOME", &cli_home);
        command
    };
    assert!(cli(&["id"]).output().unwrap().status.success());

    // 1. Without a paired machine, the chat ends with its code. A file offered
    //    in a chat by code shows its progress on both sides.
    let use_elsewhere = |code: Code| {
        let request = Request::ReceiveWithCode {
            code,
            folder: folder.clone(),
        };
        let other = Running::start(&toolbox, request);
        assert_eq!(other.failure(), FailureKind::CodeMismatch);
    };
    let serve = || Running::start(&toolbox, Request::ChatServe { peers_only: false });
    let alone = serve();
    use_elsewhere(alone.code());
    assert_eq!(alone.failure(), FailureKind::CodeMismatch);

    let host = serve();
    let guest = Running::start(&toolbox, Request::ChatConnectCode { code: host.code() });
    confirm_numbers(&host, &guest);
    for side in [&host, &guest] {
        side.until(|event| matches!(event, Event::Chat(ChatEvent::Ready { .. })).then_some(()));
    }
    let source = work.path().join("big.bin");
    let size = 2 * 1024 * 1024;
    std::fs::write(&source, vec![7u8; size]).unwrap();
    assert!(host.job.send_chat(ChatCommand::SendOffer(source)));
    let id = guest.until(|event| match event {
        Event::Chat(ChatEvent::Offer(offer)) => Some(offer.id),
        _ => None,
    });
    let accept = ChatCommand::AcceptOffer {
        id,
        folder: folder.clone(),
    };
    assert!(guest.job.send_chat(accept));
    for side in [&host, &guest] {
        let mut shown = Vec::new();
        side.until(|event| match event {
            Event::Chat(ChatEvent::OfferStatus { status, .. }) => match status {
                ChatOfferStatus::Transferring { done, total } => {
                    assert_eq!(total, size as u64);
                    shown.push(done);
                    None
                }
                ChatOfferStatus::Completed { .. } => Some(()),
                _ => None,
            },
            _ => None,
        });
        let midway = shown.iter().filter(|done| (1..size as u64).contains(done));
        assert!(midway.count() >= 2, "{shown:?}");
        assert!(shown.is_sorted(), "{shown:?}");
    }
    host.job.stop();
    host.end().unwrap();
    // Nothing about the finished transfer came after its final status.
    guest.until(|event| match event {
        Event::Chat(ChatEvent::OfferStatus { status, .. }) => panic!("late {status:?}"),
        Event::Finished(_) => Some(()),
        _ => None,
    });

    // 2. With a paired machine, a failed code only ends the code.
    pair_homes((&app_home, "app"), (&cli_home, "cli"));
    let code_ended = |host: &Running| {
        host.until(|event| match event {
            Event::Warning(Warning::CodeEnded { expired: false }) => Some(()),
            Event::Finished(result) => panic!("the chat ended: {result:?}"),
            _ => None,
        });
        host.step(Step::WaitingForPeer);
    };
    let host = serve();
    use_elsewhere(host.code());
    code_ended(&host);
    host.job.stop();
    assert_eq!(host.failure(), FailureKind::Stopped { kept: None });

    // Cancelling the number refuses that machine, not the paired ones.
    let host = serve();
    let guest = Running::start(&toolbox, Request::ChatConnectCode { code: host.code() });
    let _open = guest.number();
    host.number().1.cancel();
    assert_eq!(guest.failure(), FailureKind::NumberRefused);
    code_ended(&host);
    let mut client = cli(&["chat", "connect", "peer:app"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let admission = host.until(|event| match event {
        Event::Chat(ChatEvent::Ready { admission }) => Some(admission),
        _ => None,
    });
    assert_eq!(
        admission,
        ChatAdmission::PairedMachine { peer: "cli".into() }
    );
    drop(client.stdin.take());
    assert!(matches!(
        host.end().unwrap(),
        Outcome::ChatEnded {
            peer_left: true,
            ..
        }
    ));
    assert!(client.wait().unwrap().success());

    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe {
        std::env::remove_var("IROH_TOOLBOX_HOME");
        std::env::remove_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS");
    }
}

/// A fetch from a paired machine says how much it kept when it is lost or
/// stopped, and that data can be resumed or discarded.
#[test]
#[ignore = "requires an official iroh-relay binary"]
fn app_fetch_keeps_resumes_and_discards_partial_data() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let relay = LocalRelay::start(None);
    let work = tempfile::tempdir().unwrap();
    let cfg = relay.write_config(work.path());
    let (app_home, cli_home) = (work.path().join("app-home"), work.path().join("cli-home"));
    let folder = work.path().join("received");
    std::fs::create_dir(&folder).unwrap();
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::set_var("IROH_TOOLBOX_HOME", &app_home) };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg.clone()), rt.handle().clone()).unwrap();
    rt.block_on(toolbox.machine()).unwrap();
    let share = |args: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"))
            .arg("--config")
            .arg(&cfg)
            .args(args)
            .env("IROH_TOOLBOX_HOME", &cli_home)
            .env("IROH_TOOLBOX_TEST_SERVE_DELAY_MS", "4")
            .env("IROH_TOOLBOX_TEST_SERVE_CUT_BYTES", "1048576")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, ready) = mpsc::channel();
        let errors = BufReader::new(child.stderr.take().unwrap());
        thread::spawn(move || {
            for line in errors.lines().map_while(Result::ok) {
                if line.contains("Sharing ") {
                    let _ = tx.send(());
                }
            }
        });
        (child, ready)
    };
    assert!(share(&["id"]).0.wait().unwrap().success());
    pair_homes((&app_home, "app"), (&cli_home, "cli"));
    let fetch = || {
        let request = Request::ReceiveFromPeer {
            peer: "cli".into(),
            folder: folder.clone(),
        };
        Running::start(&toolbox, request)
    };

    let source = work.path().join("big.bin");
    let data: Vec<u8> = (0..4 * 1024 * 1024u32).map(|v| (v % 251) as u8).collect();
    std::fs::write(&source, &data).unwrap();
    let args = ["send", source.to_str().unwrap(), "--peers-only", "--share"];
    let (mut server, ready) = share(&args);
    ready.recv_timeout(Duration::from_secs(20)).unwrap();
    let FailureKind::Lost { kept: Some(lost) } = fetch().failure() else {
        panic!("the first fetch is cut and keeps its data");
    };
    assert!(lost > 0);
    assert_eq!(partial_dirs(&folder).len(), 1);
    let stopped = fetch();
    stopped.received_bytes(lost + 1);
    stopped.job.stop();
    let kind = stopped.failure();
    assert!(
        matches!(kind, FailureKind::Stopped { kept: Some(kept) } if kept >= lost),
        "{kind:?} after {lost}"
    );
    assert_eq!(partial_dirs(&folder).len(), 1);
    // Another peer or folder has nothing to discard.
    rt.block_on(toolbox.discard_fetch("cli", work.path()))
        .unwrap();
    rt.block_on(toolbox.discard_fetch("nas", &folder)).unwrap();
    assert_eq!(partial_dirs(&folder).len(), 1);
    rt.block_on(toolbox.discard_fetch("cli", &folder)).unwrap();
    assert!(partial_dirs(&folder).is_empty());
    assert!(matches!(
        fetch().end().unwrap(),
        Outcome::ReceivedFromPeer { files: 1, .. }
    ));
    assert_eq!(std::fs::read(folder.join("big.bin")).unwrap(), data);
    let _ = server.kill();
    let _ = server.wait();

    let hidden = work.path().join(".hidden");
    std::fs::write(&hidden, b"content").unwrap();
    let args = ["send", hidden.to_str().unwrap(), "--peers-only", "--share"];
    let (mut server, ready) = share(&args);
    ready.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(
        fetch().failure(),
        FailureKind::NamesRefused { hidden: true }
    );
    let _ = server.kill();
    let _ = server.wait();

    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::remove_var("IROH_TOOLBOX_HOME") };
}

/// A side that stops never makes the other one show a success or wait for
/// nothing: a receiver that stopped may resume, a sender that stopped is gone.
#[test]
#[ignore = "requires an official iroh-relay binary"]
fn app_stopping_one_side_tells_the_other_what_happened() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let relay = LocalRelay::start(None);
    let work = tempfile::tempdir().unwrap();
    let cfg = relay.write_config(work.path());
    let folder = work.path().join("received");
    std::fs::create_dir(&folder).unwrap();
    let source = work.path().join("big.bin");
    let data: Vec<u8> = (0..4 * 1024 * 1024u32).map(|v| (v % 251) as u8).collect();
    std::fs::write(&source, &data).unwrap();
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::set_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS", "4") };
    let rt = runtime();
    let toolbox = Toolbox::open(Some(cfg), rt.handle().clone()).unwrap();
    let receive = |code: &Code| Request::ReceiveWithCode {
        code: code.clone(),
        folder: folder.clone(),
    };
    let send = || {
        let path = source.clone();
        Running::start(&toolbox, Request::SendWithCode { path })
    };

    // The receiver stops once it holds everything, before anything is published.
    let sender = send();
    let code = sender.code();
    let job = Arc::new(Mutex::new(None::<Job>));
    let (tx, events) = mpsc::channel();
    let stopping = Arc::clone(&job);
    let started = toolbox.start(receive(&code), move |event| {
        if matches!(event, Event::Progress { done, total } if total > 0 && done == total) {
            stopping.lock().unwrap().as_ref().unwrap().stop();
        }
        let _ = tx.send(event);
    });
    *job.lock().unwrap() = Some(started);
    let number = |mut pick: Box<dyn FnMut(Event) -> bool>| loop {
        if pick(events.recv_timeout(Duration::from_secs(30)).unwrap()) {
            break;
        }
    };
    let (sender_mine, sender_reply) = sender.number();
    let mut sender_reply = Some(sender_reply);
    number(Box::new(move |event| match event {
        Event::Ask(Question::Number { mine, reply, .. }) => {
            sender_reply.take().unwrap().answer(mine);
            reply.answer(sender_mine.clone());
            true
        }
        _ => false,
    }));
    number(Box::new(|event| match event {
        Event::Finished(result) => {
            let kind = result.unwrap_err().kind;
            assert!(
                matches!(kind, FailureKind::Stopped { kept: Some(kept) } if kept >= 4 * 1024 * 1024),
                "{kind:?}"
            );
            true
        }
        _ => false,
    }));
    assert!(!folder.join("big.bin").exists());
    // The sender must not claim a success: it waits for the receiver to resume.
    sender.until(|event| match event {
        Event::Step(Step::Reconnecting) => Some(()),
        Event::Finished(result) => panic!("the sender ended too early: {result:?}"),
        _ => None,
    });
    // Nothing is left to download, yet the sender learns that it can end.
    let resumed = Running::start(&toolbox, receive(&code));
    assert!(matches!(
        resumed.end().unwrap(),
        Outcome::Received { files: 1, .. }
    ));
    assert!(matches!(
        sender.end().unwrap(),
        Outcome::SentWithCode { files: 1, .. }
    ));
    assert_eq!(std::fs::read(folder.join("big.bin")).unwrap(), data);
    std::fs::remove_file(folder.join("big.bin")).unwrap();

    // The sender stops midway: the receiver ends at once and keeps nothing,
    // since this code can never be used again.
    let sender = send();
    let receiver = Running::start(&toolbox, receive(&sender.code()));
    confirm_numbers(&sender, &receiver);
    receiver.received_bytes(1024 * 1024);
    sender.job.stop();
    assert_eq!(sender.failure(), FailureKind::Stopped { kept: None });
    assert_eq!(receiver.failure(), FailureKind::SenderStopped);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);

    drop(toolbox);
    drop(rt);
    // SAFETY: serialized by SERIAL with no runtime threads alive.
    unsafe { std::env::remove_var("IROH_TOOLBOX_TEST_SERVE_DELAY_MS") };
}
