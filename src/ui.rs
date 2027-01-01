//! Bridge between the core operations and either the terminal or the desktop app.
//!
//! `Ui::Terminal` keeps every command's stdout/stderr text and terminal prompts
//! unchanged. `Ui::App` delivers typed steps, throttled progress, questions with
//! cancel-by-default reply handles, warnings and cooperative stop requests.
use std::{
    fmt,
    io::IsTerminal,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::Result;
use tokio::sync::{oneshot, watch};
use zeroize::Zeroizing;

use crate::{
    app::{
        ChatEvent, Code, DiagnosticEvent, Event, Failure, Incoming, Outcome, PeerNameIssue,
        Question, Reply, Secret, Step, Warning,
    },
    publication::Existing,
};

/// Minimum interval between progress events sent to the app (at most 10/s).
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Marker error returned when a job is stopped cooperatively via [`crate::app::Job::stop`].
#[derive(Debug)]
pub(crate) struct Stopped;

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stopped")
    }
}

impl std::error::Error for Stopped {}

/// Marker error returned when the user cancels or drops a passphrase prompt.
#[derive(Debug)]
pub(crate) struct PassphraseCancelled;

impl fmt::Display for PassphraseCancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("passphrase entry cancelled")
    }
}

impl std::error::Error for PassphraseCancelled {}

tokio::task_local! {
    /// Active job UI on the current async task, used by `identity::ask_passphrase`
    /// so passphrase prompts during a job arrive on that job's event stream and
    /// cancel immediately if the job stops.
    static JOB_UI: Ui;
}

/// Runs `future` with `ui` as the active job UI for passphrase prompts.
pub(crate) async fn scope<T>(ui: Ui, future: impl std::future::Future<Output = T>) -> T {
    JOB_UI.scope(ui, future).await
}

/// Returns the active job UI on this task, if any.
pub(crate) fn current_job_ui() -> Option<Ui> {
    JOB_UI.try_with(Clone::clone).ok()
}

type EventCallback = Box<dyn Fn(Event) + Send + Sync>;

struct EventSink {
    callback: EventCallback,
    finished: bool,
}

/// Per-job communication channel for the desktop app.
pub struct AppUi {
    sink: Mutex<EventSink>,
    stop_tx: watch::Sender<bool>,
    stop_rx: watch::Receiver<bool>,
    last_progress: Mutex<Option<Instant>>,
    /// When set, progress updates are routed to this callback (used by inbox
    /// transfers so per-transfer progress emits `Event::Incoming`).
    progress_sink: Option<Arc<dyn Fn(u64, u64) + Send + Sync>>,
}

impl AppUi {
    pub(crate) fn new(callback: impl Fn(Event) + Send + Sync + 'static) -> Arc<Self> {
        let (stop_tx, stop_rx) = watch::channel(false);
        Arc::new(Self {
            sink: Mutex::new(EventSink {
                callback: Box::new(callback),
                finished: false,
            }),
            stop_tx,
            stop_rx,
            last_progress: Mutex::new(None),
            progress_sink: None,
        })
    }

    /// Creates a child view sharing the stop signal and event sink, but routing
    /// progress callbacks to `progress_sink` instead of top-level `Event::Progress`.
    pub(crate) fn for_incoming(
        self: &Arc<Self>,
        progress_sink: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> Arc<Self> {
        // Share the parent's stop signal; events emitted via the child still
        // go through the parent's serialized `emit`.
        let parent = Arc::clone(self);
        let stop_tx = self.stop_tx.clone();
        let stop_rx = self.stop_rx.clone();
        Arc::new(Self {
            sink: Mutex::new(EventSink {
                callback: Box::new(move |event| parent.emit(event)),
                finished: false,
            }),
            stop_tx,
            stop_rx,
            last_progress: Mutex::new(None),
            progress_sink: Some(Arc::new(progress_sink)),
        })
    }

    pub(crate) fn request_stop(&self) {
        self.stop_tx.send_replace(true);
    }

    pub(crate) fn is_stopped(&self) -> bool {
        *self.stop_rx.borrow()
    }

    pub(crate) async fn stopped(&self) {
        let mut rx = self.stop_rx.clone();
        if *rx.borrow_and_update() {
            return;
        }
        let _ = rx.wait_for(|stopped| *stopped).await;
    }

    /// Emits `event` in order; silently drops anything after `Finished`.
    pub(crate) fn emit(&self, event: Event) {
        let mut sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        if sink.finished {
            return;
        }
        if matches!(event, Event::Finished(_)) {
            sink.finished = true;
        }
        (sink.callback)(event);
    }

    /// Sends the terminal `Event::Finished` once, guaranteed last.
    pub(crate) fn finish(&self, result: std::result::Result<Outcome, Failure>) {
        self.emit(Event::Finished(result));
    }

    pub(crate) fn step(&self, step: Step) {
        if self.progress_sink.is_some() {
            // Inbox child transfers report status through `Event::Incoming`, not top-level steps.
            return;
        }
        *self.last_progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.emit(Event::Step(step));
    }

    pub(crate) fn progress(&self, done: u64, total: u64, force: bool) {
        let done = done.min(total);
        {
            let mut last = self.last_progress.lock().unwrap_or_else(|e| e.into_inner());
            if !force && last.is_some_and(|when| when.elapsed() < PROGRESS_INTERVAL) {
                return;
            }
            *last = Some(Instant::now());
        }
        if let Some(sink) = &self.progress_sink {
            sink(done, total);
        } else {
            self.emit(Event::Progress { done, total });
        }
    }

    pub(crate) fn code(&self, words: Zeroizing<String>) {
        self.emit(Event::Code(Code::from_generated(words)));
    }

    pub(crate) fn incoming(&self, incoming: Incoming) {
        self.emit(Event::Incoming(incoming));
    }

    pub(crate) fn warning(&self, warning: Warning) {
        self.emit(Event::Warning(warning));
    }

    pub(crate) fn diagnostic(&self, event: DiagnosticEvent) {
        self.emit(Event::Diagnostic(event));
    }

    pub(crate) fn chat(&self, event: ChatEvent) {
        self.emit(Event::Chat(event));
    }

    pub(crate) async fn ask_number(
        &self,
        mine: String,
        attempts_left: usize,
    ) -> Result<Option<String>> {
        if self.is_stopped() {
            return Err(Stopped.into());
        }
        let (tx, rx) = oneshot::channel();
        self.emit(Event::Ask(Question::Number {
            mine,
            attempts_left,
            reply: Reply::new(tx),
        }));
        tokio::select! {
            // Stopping may drop the question too, which is not a refusal.
            biased;
            () = self.stopped() => Err(Stopped.into()),
            answer = rx => Ok(answer.ok().flatten()),
        }
    }

    pub(crate) async fn ask_peer_name(
        &self,
        issue: PeerNameIssue,
        reason: String,
    ) -> Result<Option<String>> {
        if self.is_stopped() {
            return Err(Stopped.into());
        }
        let (tx, rx) = oneshot::channel();
        self.emit(Event::Ask(Question::PeerName {
            issue,
            reason,
            reply: Reply::new(tx),
        }));
        tokio::select! {
            // Stopping may drop the question too, which is not a refusal.
            biased;
            () = self.stopped() => Err(Stopped.into()),
            answer = rx => Ok(answer.ok().flatten()),
        }
    }

    pub(crate) async fn ask_replace(&self, existing: Existing) -> Result<bool> {
        if self.is_stopped() {
            return Err(Stopped.into());
        }
        let folder = existing.output().to_owned();
        let replaced = existing
            .replaced
            .keys()
            .map(|path| path.strip_prefix(&folder).unwrap_or(path).to_owned())
            .collect();
        let merged = existing
            .merged
            .iter()
            .map(|path| path.strip_prefix(&folder).unwrap_or(path).to_owned())
            .collect();
        let (tx, rx) = oneshot::channel();
        self.emit(Event::Ask(Question::Replace {
            folder,
            replaced,
            merged,
            reply: Reply::new(tx),
        }));
        tokio::select! {
            // Stopping may drop the question too, which is not a refusal.
            biased;
            () = self.stopped() => Err(Stopped.into()),
            answer = rx => Ok(matches!(answer, Ok(Some(true)))),
        }
    }

    /// Asks for the machine key passphrase from inside a `block_in_place` section.
    pub(crate) fn ask_passphrase_blocking(&self, wrong_before: bool) -> Result<Zeroizing<String>> {
        if self.is_stopped() {
            return Err(Stopped.into());
        }
        let (tx, rx) = oneshot::channel::<Option<Secret>>();
        self.emit(Event::Ask(Question::Passphrase {
            wrong_before,
            reply: Reply::new(tx),
        }));
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => handle.block_on(async {
                tokio::select! {
                    answer = rx => match answer {
                        Ok(Some(secret)) => Ok(secret.into_zeroizing()),
                        _ => Err(anyhow::Error::new(PassphraseCancelled)),
                    },
                    () = self.stopped() => Err(anyhow::Error::new(Stopped)),
                }
            }),
            Err(_) => {
                // Fallback when called outside a Tokio runtime (blocking thread).
                match rx.blocking_recv() {
                    Ok(Some(secret)) => Ok(secret.into_zeroizing()),
                    _ => Err(anyhow::Error::new(PassphraseCancelled)),
                }
            }
        }
    }
}

/// Terminal or desktop app output/interaction target carried by [`crate::config::Settings`].
#[derive(Clone, Default)]
pub enum Ui {
    #[default]
    Terminal,
    App(Arc<AppUi>),
}

impl Ui {
    pub(crate) fn is_terminal(&self) -> bool {
        matches!(self, Self::Terminal)
    }

    /// Whether this UI can ask interactive questions (confirmation numbers, peer names).
    pub(crate) fn can_prompt(&self) -> bool {
        match self {
            Self::Terminal => std::io::stdin().is_terminal(),
            Self::App(_) => true,
        }
    }

    pub(crate) fn app(&self) -> Option<&Arc<AppUi>> {
        match self {
            Self::Terminal => None,
            Self::App(app) => Some(app),
        }
    }

    pub(crate) fn step(&self, step: Step) {
        if let Self::App(app) = self {
            app.step(step);
        }
    }

    pub(crate) fn progress(&self, done: u64, total: u64, force: bool) {
        if let Self::App(app) = self {
            app.progress(done, total, force);
        }
    }

    pub(crate) fn code(&self, words: Zeroizing<String>) {
        if let Self::App(app) = self {
            app.code(words);
        }
    }

    pub(crate) fn incoming(&self, incoming: Incoming) {
        if let Self::App(app) = self {
            app.incoming(incoming);
        }
    }

    pub(crate) fn warning(&self, warning: Warning) {
        if let Self::App(app) = self {
            app.warning(warning);
        }
    }

    pub(crate) fn diagnostic(&self, event: DiagnosticEvent) {
        if let Self::App(app) = self {
            app.diagnostic(event);
        }
    }

    pub(crate) fn chat(&self, event: ChatEvent) {
        if let Self::App(app) = self {
            app.chat(event);
        }
    }

    pub(crate) fn is_stopped(&self) -> bool {
        match self {
            Self::Terminal => false,
            Self::App(app) => app.is_stopped(),
        }
    }

    /// Resolves once the app requests stopping; never resolves in terminal mode.
    pub(crate) async fn stopped(&self) {
        match self {
            Self::Terminal => std::future::pending().await,
            Self::App(app) => app.stopped().await,
        }
    }

    /// Checks whether the job was stopped and returns [`Stopped`] if so.
    pub(crate) fn check_stopped(&self) -> Result<()> {
        if self.is_stopped() {
            Err(Stopped.into())
        } else {
            Ok(())
        }
    }
}
