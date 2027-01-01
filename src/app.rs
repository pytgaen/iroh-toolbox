//! Public application interface for the desktop app (`iroh-toolbox-gui`).
//!
//! Exposes no `iroh` type, no secret key, no machine address and no `clap` type.
//! Every flow reuses the core pairing, transfer, publication and identity logic
//! with the CLI's default limits.
use std::{
    collections::{HashMap, VecDeque},
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::{runtime::Handle, sync::oneshot};
use zeroize::Zeroizing;

use crate::{
    DEFAULT_MAX_BYTES, INBOX_MAX_BYTES, bench, chat,
    cli::Options,
    config::Settings,
    files, identity, network, pair, pairing,
    partial::Partial,
    peer_files,
    peers::PeerBook,
    ping, progress,
    publication::ConfirmationRequest,
    slot,
    ui::{self, AppUi, PassphraseCancelled, Stopped, Ui},
};

/// Maximum time to wait for graceful endpoint shutdown after [`Job::stop`].
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
/// Transfer deadline in seconds (matches CLI default).
pub(crate) const TRANSFER_TIMEOUT_SECS: f64 = 3600.0;
/// Pairing deadline in seconds, confirmation numbers included (matches CLI default).
pub(crate) const PAIRING_TIMEOUT_SECS: f64 = 300.0;
/// Bounded in-memory log limits for captured `note!` lines.
const MAX_LOG_LINES: usize = 500;
const MAX_LOG_BYTES: usize = 64 * 1024;
/// Largest chat message, in UTF-8 bytes; [`ChatCommand::SendText`] refuses more.
pub const CHAT_TEXT_LIMIT: usize = chat::TEXT_LIMIT;

/// A validated one-use pairing code. Its words are hidden from [`fmt::Debug`]
/// and wiped from memory on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    words: Zeroizing<String>,
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code([REDACTED])")
    }
}

impl Code {
    /// Parses and validates a code, accepting an optional `code:` prefix and
    /// extra spaces, before any network activity.
    pub fn parse(input: &str) -> Result<Self, Failure> {
        let trimmed = input.trim();
        let raw = if trimmed
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("code:"))
        {
            &trimmed[5..]
        } else {
            trimmed
        };
        let normalized = pairing::normalize_code(raw).map_err(|error| Failure {
            kind: FailureKind::Other,
            details: progress::safe_text(&format!("{error:#}")),
        })?;
        Ok(Self {
            words: Zeroizing::new(normalized),
        })
    }

    pub(crate) fn from_generated(words: Zeroizing<String>) -> Self {
        Self { words }
    }

    /// Individual lowercase words for display.
    pub fn words(&self) -> Vec<&str> {
        self.words.split('-').collect()
    }

    /// Hyphenated canonical form, for secret clipboard copy only.
    pub fn as_str(&self) -> &str {
        &self.words
    }
}

/// Secret text (such as a passphrase), hidden from [`fmt::Debug`] and zeroized on drop.
pub struct Secret(Zeroizing<String>);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}

impl Secret {
    pub fn new(value: String) -> Self {
        Self(Zeroizing::new(value))
    }

    pub(crate) fn into_zeroizing(self) -> Zeroizing<String> {
        self.0
    }
}

/// One-shot reply handle for an interactive question. Dropping it, or calling
/// [`Reply::cancel`], always cancels: no question is accepted by default.
pub struct Reply<T> {
    tx: Option<oneshot::Sender<Option<T>>>,
}

impl<T> fmt::Debug for Reply<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reply(..)")
    }
}

impl<T> Reply<T> {
    pub(crate) fn new(tx: oneshot::Sender<Option<T>>) -> Self {
        Self { tx: Some(tx) }
    }

    /// Sends the user's answer.
    pub fn answer(mut self, value: T) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(value));
        }
    }

    /// Cancels the question.
    pub fn cancel(mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(None);
        }
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(None);
        }
    }
}

/// Passphrase request sent to the process-wide handler installed by the app.
#[derive(Debug)]
pub struct PassphrasePrompt {
    pub wrong_before: bool,
    pub reply: Reply<Secret>,
}

/// Relay selection active for this toolbox instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayInfo {
    Public,
    /// Custom relay URL (never carries credentials or bearer tokens).
    Custom(String),
    DirectOnly,
}

/// Public description of this machine (never exposes secret keys or address salts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub name: String,
    pub short_key: String,
    pub protected: bool,
    pub relay: RelayInfo,
}

/// Public description of a paired machine (never exposes address salts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub name: String,
    pub short_key: String,
    pub announced: String,
    pub paired_date: String,
}

impl Peer {
    fn from_core(peer: &crate::peers::Peer) -> Self {
        Self {
            name: peer.name.clone(),
            short_key: identity::short_key(&peer.machine()),
            announced: peer.announced.clone(),
            paired_date: peer.paired_date().to_owned(),
        }
    }
}

/// Benchmark transfer direction for [`Request::BenchConnect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchDirection {
    Upload,
    Download,
    Both,
}

/// Result of a [`Request::RelayCheck`] probe.
#[derive(Clone, Debug, PartialEq)]
pub struct RelayCheckResult {
    pub relay: String,
    pub custom: bool,
    pub registration_ms: f64,
}

/// One ping round-trip measurement emitted by [`Request::PingConnect`].
#[derive(Clone, Debug, PartialEq)]
pub struct PingSample {
    pub seq: u64,
    pub rtt_ms: f64,
    pub route: String,
    pub carrier: String,
}

/// Summary of one direction measured by [`Request::BenchConnect`].
#[derive(Clone, Debug, PartialEq)]
pub struct BenchResult {
    pub direction: BenchDirection,
    pub bytes: u64,
    pub seconds: f64,
    pub mbps: f64,
    pub route: String,
    pub carrier: String,
}

/// Live measurement updates emitted during ping or benchmark operations.
#[derive(Clone, Debug, PartialEq)]
pub enum DiagnosticEvent {
    PingSample(PingSample),
    BenchPhase {
        direction: BenchDirection,
        done: u64,
        total: u64,
        mbps: f64,
        route: String,
    },
}

/// How the participant in a live chat session was admitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatAdmission {
    Code,
    PairedMachine { peer: String },
}

/// Metadata of a pending outgoing or incoming chat file offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatOffer {
    pub id: u64,
    pub outgoing: bool,
    pub name: String,
    pub bytes: u64,
    pub files: usize,
}

/// Lifecycle updates for an outgoing or incoming chat file offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatOfferStatus {
    Preparing {
        name: String,
    },
    Pending,
    Accepted,
    Transferring {
        done: u64,
        total: u64,
    },
    Completed {
        path: Option<PathBuf>,
        files: usize,
        bytes: u64,
    },
    Refused,
    Withdrawn,
    Cancelled,
    Expired,
    Failed(String),
}

/// Live events emitted during a running chat session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatEvent {
    Ready {
        admission: ChatAdmission,
    },
    Reconnecting,
    Reconnected {
        resent: usize,
    },
    Message {
        seq: u64,
        text: String,
        incoming: bool,
    },
    MessageAcked {
        seq: u64,
    },
    Notice(String),
    Offer(ChatOffer),
    OfferStatus {
        id: u64,
        outgoing: bool,
        status: ChatOfferStatus,
    },
    PeerLeft,
}

/// Commands sent into an active chat [`Job`] via [`Job::send_chat`].
#[derive(Clone, Debug)]
pub enum ChatCommand {
    SendText(String),
    SendOffer(PathBuf),
    CancelOffer,
    AcceptOffer { id: u64, folder: PathBuf },
    RejectOffer { id: u64 },
    Quit,
}

/// Operation started through [`Toolbox::start`].
#[derive(Clone, Debug)]
pub enum Request {
    /// Pair with another machine; `None` creates a code, `Some` joins one.
    Pair { code: Option<Code> },
    /// Send a file or folder with a one-use code.
    SendWithCode { path: PathBuf },
    /// Send a file or folder to a paired machine's inbox.
    SendToPeer { path: PathBuf, peer: String },
    /// Offer a file or folder for paired machines to fetch (`send --peers-only [--share]`).
    OfferToPeers { path: PathBuf, share: bool },
    /// Fetch a file or folder offered by a paired machine (`receive peer:NAME`) into `folder`.
    ReceiveFromPeer { peer: String, folder: PathBuf },
    /// Receive files with a one-use code into `folder`.
    ReceiveWithCode { code: Code, folder: PathBuf },
    /// Run the paired-machine inbox saving into `folder` until stopped.
    Inbox { folder: PathBuf },
    /// Probe relay registration and latency.
    RelayCheck,
    /// Serve ping measurements to paired machines until stopped.
    PingServe,
    /// Measure round-trip latency and path against a paired machine.
    PingConnect { peer: String, count: u64 },
    /// Serve throughput benchmarks to paired machines until stopped.
    BenchServe,
    /// Measure upload/download throughput against a paired machine.
    BenchConnect {
        peer: String,
        direction: BenchDirection,
        size: u64,
    },
    /// Open a chat session (by code + paired machines, or paired machines only).
    ChatServe { peers_only: bool },
    /// Join a chat session using a one-use code (with mandatory 6-digit number check).
    ChatConnectCode { code: Code },
    /// Join a paired machine's open chat session.
    ChatConnectPeer { peer: String },
}

/// Handle to a running operation started by [`Toolbox::start`].
#[derive(Clone)]
pub struct Job {
    ui: Arc<AppUi>,
    chat_tx: Option<tokio::sync::mpsc::UnboundedSender<ChatCommand>>,
}

impl fmt::Debug for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Job(..)")
    }
}

impl Job {
    /// Requests cooperative shutdown. Returns immediately; [`Event::Finished`] follows.
    pub fn stop(&self) {
        self.ui.request_stop();
    }

    /// Sends a live command to a running chat job; returns `false` if this job is
    /// not a chat or has already ended.
    pub fn send_chat(&self, command: ChatCommand) -> bool {
        self.chat_tx
            .as_ref()
            .is_some_and(|tx| tx.send(command).is_ok())
    }
}

/// Structured lifecycle steps of an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Preparing,
    Registering,
    WaitingForPeer,
    CheckingCode,
    Connecting,
    WaitingForTurn,
    Transferring,
    Publishing,
    /// An established transfer lost its connection and is waiting or retrying.
    /// Progress keeps its last value; the next `Transferring` or `Publishing` ends it.
    Reconnecting,
}

/// Why a candidate local name for a newly paired machine cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeerNameIssue {
    Invalid { name: String },
    Reserved { name: String },
    Taken { name: String, machine: String },
}

/// Interactive question raised by a running operation.
pub enum Question {
    /// 6-digit confirmation number; the other machine's expected number never leaves core.
    Number {
        mine: String,
        attempts_left: usize,
        reply: Reply<String>,
    },
    /// Local name conflict or invalid name during pairing.
    PeerName {
        issue: PeerNameIssue,
        reason: String,
        reply: Reply<String>,
    },
    /// Existing destination files/folders before a code reception downloads contents.
    Replace {
        folder: PathBuf,
        replaced: Vec<PathBuf>,
        merged: Vec<PathBuf>,
        reply: Reply<bool>,
    },
    /// Passphrase needed to decrypt this machine's protected key.
    Passphrase {
        wrong_before: bool,
        reply: Reply<Secret>,
    },
}

impl fmt::Debug for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number {
                attempts_left,
                reply,
                ..
            } => f
                .debug_struct("Number")
                .field("mine", &"[REDACTED]")
                .field("attempts_left", attempts_left)
                .field("reply", reply)
                .finish(),
            Self::PeerName {
                issue,
                reason,
                reply,
            } => f
                .debug_struct("PeerName")
                .field("issue", issue)
                .field("reason", reason)
                .field("reply", reply)
                .finish(),
            Self::Replace {
                folder,
                replaced,
                merged,
                reply,
            } => f
                .debug_struct("Replace")
                .field("folder", folder)
                .field("replaced", replaced)
                .field("merged", merged)
                .field("reply", reply)
                .finish(),
            Self::Passphrase {
                wrong_before,
                reply,
            } => f
                .debug_struct("Passphrase")
                .field("wrong_before", wrong_before)
                .field("reply", reply)
                .finish(),
        }
    }
}

/// Why a paired machine's inbox refused an offer, or why our inbox refused one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerRefusal {
    TooLarge,
    Exists,
    UnsafeNames,
    HiddenNames,
    Busy,
    Failed,
}

/// Progress or result of one transfer arriving at the inbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    pub id: u64,
    pub peer: String,
    pub name: String,
    pub bytes: u64,
    pub status: IncomingStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IncomingStatus {
    Waiting,
    Receiving {
        done: u64,
        total: u64,
    },
    Received {
        folder: PathBuf,
        path: PathBuf,
        files: usize,
        bytes: u64,
    },
    Identical {
        folder: PathBuf,
        path: PathBuf,
    },
    Refused(PeerRefusal),
    Interrupted,
    Failed(String),
}

/// Non-fatal operational warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Warning {
    AddressTaken {
        slot: String,
    },
    AddressRestored {
        slot: String,
    },
    CodeNotVisible,
    CodeVisible,
    /// Chat host only: the one-use code can no longer be used, but paired machines
    /// may still join and the job goes on.
    CodeEnded {
        expired: bool,
    },
}

/// Successful completion of a [`Request`].
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Paired {
        peer: Peer,
        confirmed: bool,
    },
    SentWithCode {
        name: String,
        files: usize,
        bytes: u64,
    },
    SentToPeer {
        peer: String,
        name: String,
        files: usize,
        bytes: u64,
        identical: bool,
    },
    OfferedToPeer {
        peer: Option<String>,
        name: String,
        files: usize,
        bytes: u64,
        identical: bool,
        share: bool,
    },
    ReceivedFromPeer {
        peer: String,
        names: Vec<String>,
        folder: PathBuf,
        path: PathBuf,
        files: usize,
        bytes: u64,
        identical: bool,
    },
    Received {
        names: Vec<String>,
        folder: PathBuf,
        path: PathBuf,
        files: usize,
        bytes: u64,
    },
    InboxStopped,
    RelayChecked(RelayCheckResult),
    PingStopped,
    PingDone {
        peer: String,
        samples: Vec<PingSample>,
    },
    BenchStopped,
    BenchDone {
        peer: String,
        results: Vec<BenchResult>,
    },
    ChatEnded {
        peer_left: bool,
        undelivered: usize,
    },
}

/// Event emitted in order by a running [`Job`].
#[derive(Debug)]
pub enum Event {
    Step(Step),
    Code(Code),
    Progress { done: u64, total: u64 },
    Ask(Question),
    Incoming(Incoming),
    Warning(Warning),
    Diagnostic(DiagnosticEvent),
    Chat(ChatEvent),
    Finished(Result<Outcome, Failure>),
}

/// Classified error for the desktop app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub details: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.details)
    }
}

impl std::error::Error for Failure {}

impl Failure {
    fn other(details: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Other,
            details: progress::safe_text(&details.into()),
        }
    }

    fn stopped(kept: Option<u64>) -> Self {
        Self {
            kind: FailureKind::Stopped { kept },
            details: "stopped".into(),
        }
    }
}

/// High-level failure category driving user-facing messages and actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailureKind {
    NoAnswer,
    WrongCode,
    /// Nobody used the code this machine created in time.
    CodeExpired,
    /// The other machine uses the code for another action or runs an incompatible
    /// version, or it reported such a difference.
    CodeMismatch,
    NumberRefused,
    NumberSkipped,
    /// The other machine stopped or closed during pairing or the number check.
    OtherStopped,
    /// The time limit or a lost network ended a pairing that both machines had started.
    PairingInterrupted,
    /// This machine refused a reception because of hidden or unsafe names.
    NamesRefused {
        hidden: bool,
    },
    /// The receiver ended a code transfer without keeping the files.
    NotReceived,
    /// The sender stopped a code transfer for good: its code cannot resume it.
    SenderStopped,
    TooLarge,
    PeerNotReceiving {
        peer: String,
    },
    PeerUnavailable {
        peer: String,
    },
    PeerRefused {
        peer: String,
        reason: PeerRefusal,
    },
    NotPaired {
        peer: String,
    },
    Lost {
        kept: Option<u64>,
    },
    OutcomeUnknown {
        peer: String,
    },
    /// The folder cannot be used; nothing else was spent, so another one will do.
    Destination,
    /// The folder could not be written, or a replacement was declined, after the
    /// code was used: another attempt needs a new code.
    DestinationCodeUsed,
    /// The transfer reached its time limit.
    TimedOut {
        kept: Option<u64>,
    },
    SlotBusy,
    Passphrase,
    Offline,
    Stopped {
        kept: Option<u64>,
    },
    Other,
}

struct LogBuffer {
    lines: VecDeque<String>,
    bytes: usize,
}

impl LogBuffer {
    fn new() -> Self {
        Self {
            lines: VecDeque::new(),
            bytes: 0,
        }
    }

    fn push(&mut self, line: String) {
        let len = line.len();
        self.lines.push_back(line);
        self.bytes = self.bytes.saturating_add(len);
        while self.lines.len() > MAX_LOG_LINES || self.bytes > MAX_LOG_BYTES {
            let Some(oldest) = self.lines.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(oldest.len());
        }
    }
}

/// Entry point used by the desktop app to inspect local state and run jobs.
#[derive(Clone)]
pub struct Toolbox {
    settings: Settings,
    runtime: Handle,
    logs: Arc<Mutex<LogBuffer>>,
    fetches: Arc<Fetches>,
}

impl Toolbox {
    /// Opens the toolbox with optional `--config FILE` and a multi-threaded Tokio runtime.
    /// Captures core `note!` output into a bounded in-memory log so the GUI never writes
    /// to a potentially closed stderr pipe.
    pub fn open(config: Option<PathBuf>, runtime: Handle) -> Result<Self, Failure> {
        if runtime.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
            return Err(Failure::other(
                "Toolbox requires a multi-threaded Tokio runtime",
            ));
        }
        let options = Options {
            config,
            ..Default::default()
        };
        let settings = Settings::load(&options).map_err(|error| Failure {
            kind: FailureKind::Other,
            details: progress::safe_text(&format!("{error:#}")),
        })?;
        // Never fall back to `/dev/tty` or install terminal signal handlers in an app process.
        identity::ensure_app_passphrase_provider(Arc::new(|_| {
            Err(anyhow::Error::new(PassphraseCancelled))
        }));
        let logs = Arc::new(Mutex::new(LogBuffer::new()));
        let sink = Arc::clone(&logs);
        let redactor = settings.clone();
        progress::attach_console(Box::new(move |text| {
            let mut buffer = sink.lock().unwrap_or_else(|e| e.into_inner());
            for line in text.lines() {
                buffer.push(progress::safe_text(&redactor.redact(line)));
            }
            Ok(())
        }));
        Ok(Self {
            settings,
            runtime,
            logs,
            fetches: Arc::default(),
        })
    }

    /// Registers the process-wide passphrase handler used when unlocking a protected
    /// machine key outside an active job (such as [`Toolbox::machine`]).
    pub fn set_passphrase_handler(handler: impl Fn(PassphrasePrompt) + Send + Sync + 'static) {
        let handler = Arc::new(handler);
        identity::set_passphrase_provider(Arc::new(move |wrong_before| {
            let (tx, rx) = oneshot::channel::<Option<Secret>>();
            handler(PassphrasePrompt {
                wrong_before,
                reply: Reply::new(tx),
            });
            let answer = match tokio::runtime::Handle::try_current() {
                Ok(handle) => handle.block_on(rx),
                Err(_) => rx.blocking_recv(),
            };
            match answer {
                Ok(Some(secret)) => Ok(secret.into_zeroizing()),
                _ => Err(anyhow::Error::new(PassphraseCancelled)),
            }
        }));
    }

    /// Returns the relay configuration currently in effect.
    pub fn relay(&self) -> RelayInfo {
        relay_info(&self.settings)
    }

    /// Returns the configuration directory holding the identity and peer book.
    pub fn config_dir() -> Result<PathBuf, Failure> {
        identity::home().map_err(|error| Failure::other(format!("{error:#}")))
    }

    /// Returns the recent captured diagnostic log lines (redacted and bounded).
    pub fn recent_logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lines
            .iter()
            .cloned()
            .collect()
    }

    /// Loads this machine's identity (creating it if absent) and name.
    /// May invoke the passphrase handler when the identity is protected.
    pub async fn machine(&self) -> Result<Machine, Failure> {
        let settings = self.settings.clone();
        self.runtime
            .spawn_blocking(move || -> anyhow::Result<Machine> {
                let (identity, _) = identity::Identity::load_or_create()?;
                let name = identity::machine_name()?;
                Ok(Machine {
                    name,
                    short_key: identity::short_key(&identity.address().machine),
                    protected: identity.is_protected(),
                    relay: relay_info(&settings),
                })
            })
            .await
            .map_err(|_| Failure::other("operation terminated unexpectedly"))?
            .map_err(|error| classify_error(&self.settings, &error, None))
    }

    /// Lists all paired machines, sorted by local name.
    pub async fn peers(&self) -> Result<Vec<Peer>, Failure> {
        self.runtime
            .spawn_blocking(move || -> anyhow::Result<Vec<Peer>> {
                let book = PeerBook::load()?;
                Ok(book.iter().map(Peer::from_core).collect())
            })
            .await
            .map_err(|_| Failure::other("operation terminated unexpectedly"))?
            .map_err(|error| classify_error(&self.settings, &error, None))
    }

    /// Sets the name announced by this machine when pairing.
    pub async fn rename_machine(&self, name: String) -> Result<(), Failure> {
        self.runtime
            .spawn_blocking(move || identity::set_machine_name(&name))
            .await
            .map_err(|_| Failure::other("operation terminated unexpectedly"))?
            .map_err(|error| classify_error(&self.settings, &error, None))
    }

    /// Renames a paired machine locally.
    pub async fn rename_peer(&self, old: String, new: String) -> Result<(), Failure> {
        self.runtime
            .spawn_blocking(move || PeerBook::update(|book| book.rename(&old, &new)))
            .await
            .map_err(|_| Failure::other("operation terminated unexpectedly"))?
            .map_err(|error| classify_error(&self.settings, &error, None))
    }

    /// Removes a paired machine; its next peer connection here is refused.
    pub async fn remove_peer(&self, name: String) -> Result<(), Failure> {
        self.runtime
            .spawn_blocking(move || PeerBook::update(|book| book.remove(&name).map(drop)))
            .await
            .map_err(|_| Failure::other("operation terminated unexpectedly"))?
            .map_err(|error| classify_error(&self.settings, &error, None))
    }

    /// Starts work on the runtime; `events` is called from runtime threads, in order,
    /// and [`Event::Finished`] is always emitted last, exactly once.
    pub fn start(&self, request: Request, events: impl Fn(Event) + Send + Sync + 'static) -> Job {
        let ui = AppUi::new(events);
        let (chat_tx, chat_rx) = if matches!(
            request,
            Request::ChatServe { .. }
                | Request::ChatConnectCode { .. }
                | Request::ChatConnectPeer { .. }
        ) {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };
        let job = Job {
            ui: Arc::clone(&ui),
            chat_tx,
        };
        let mut settings = self.settings.clone();
        settings.ui = Ui::App(Arc::clone(&ui));
        let runtime = self.runtime.clone();
        let fetches = Arc::clone(&self.fetches);
        self.runtime.spawn(async move {
            let guard = FinishGuard::new(Arc::clone(&ui));
            let worker_ui = Arc::clone(&ui);
            let mut work = runtime.spawn(ui::scope(
                Ui::App(Arc::clone(&worker_ui)),
                run_request(settings, request, worker_ui, chat_rx, fetches),
            ));
            let result = tokio::select! {
                joined = &mut work => match joined {
                    Ok(result) => result,
                    Err(_) => Err(Failure::other("operation terminated unexpectedly")),
                },
                () = ui.stopped() => {
                    match tokio::time::timeout(CLOSE_TIMEOUT, &mut work).await {
                        Ok(Ok(result)) => result,
                        Ok(Err(_)) => Err(Failure::stopped(None)),
                        Err(_) => {
                            work.abort();
                            Err(Failure::stopped(None))
                        }
                    }
                }
            };
            guard.finish(result);
        });
        job
    }

    /// Removes the verified partial data kept by a stopped code reception.
    pub async fn discard(&self, code: &Code, folder: &Path) -> Result<(), Failure> {
        let id = format!("code:{}", code.as_str());
        let folder = folder.to_owned();
        self.runtime
            .spawn_blocking(move || -> anyhow::Result<()> {
                let (_, parent) = files::destination(&folder)?;
                Partial::discard_existing(&parent, &id)
            })
            .await
            .map_err(|_| Failure::other("operation terminated unexpectedly"))?
            .map_err(|error| classify_error(&self.settings, &error, None))
    }

    /// Removes the verified partial data kept by this process's stopped or lost
    /// fetches from `peer` into `folder`; does nothing when none was kept.
    pub async fn discard_fetch(&self, peer: &str, folder: &Path) -> Result<(), Failure> {
        let fetches = Arc::clone(&self.fetches);
        let key = fetch_key(peer, folder);
        self.runtime
            .spawn_blocking(move || -> anyhow::Result<()> {
                loop {
                    let next = lock(&fetches)
                        .get(&key)
                        .and_then(|kept| kept.last().cloned());
                    let Some(kept) = next else { return Ok(()) };
                    Partial::discard_existing(&kept.parent, &kept.target)?;
                    forget_fetch(&fetches, &key, &kept);
                }
            })
            .await
            .map_err(|_| Failure::other("operation terminated unexpectedly"))?
            .map_err(|error| classify_error(&self.settings, &error, None))
    }
}

/// Partial data kept by the fetches of this process, by peer and folder.
type Fetches = Mutex<HashMap<(String, PathBuf), Vec<files::KeptPartial>>>;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn fetch_key(peer: &str, folder: &Path) -> (String, PathBuf) {
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    (peer.to_owned(), folder)
}

fn remember_fetch(fetches: &Fetches, key: (String, PathBuf), partial: files::KeptPartial) {
    let mut fetches = lock(fetches);
    let kept = fetches.entry(key).or_default();
    if !kept.contains(&partial) {
        kept.push(partial);
    }
}

fn forget_fetch(fetches: &Fetches, key: &(String, PathBuf), done: &files::KeptPartial) {
    let mut fetches = lock(fetches);
    if let Some(kept) = fetches.get_mut(key) {
        kept.retain(|kept| kept != done);
        if kept.is_empty() {
            fetches.remove(key);
        }
    }
}

/// Validates a machine or peer name according to core naming rules.
pub fn check_name(name: &str) -> Result<(), String> {
    identity::check_slot_name(name).map_err(|error| error.to_string())
}

/// Escapes control and bidirectional characters in remote text before display.
pub fn safe_text(value: &str) -> String {
    progress::safe_text(value)
}

/// Escapes control and bidirectional characters line-by-line while keeping line breaks.
pub fn safe_multiline(value: &str) -> String {
    progress::safe_multiline(value)
}

/// Formats a byte count using the core's human-readable binary units.
pub fn format_size(bytes: u64) -> String {
    progress::size(bytes)
}

/// Formats a file count (`1 file`, `12 files`).
pub fn format_file_count(count: usize) -> String {
    progress::file_count(count)
}

fn relay_info(settings: &Settings) -> RelayInfo {
    if settings.direct_only {
        RelayInfo::DirectOnly
    } else if let Some(url) = &settings.relay {
        RelayInfo::Custom(progress::safe_text(&settings.redact(url.as_str())))
    } else {
        RelayInfo::Public
    }
}

/// Ensures [`Event::Finished`] is emitted exactly once even if a task panics or cancels.
struct FinishGuard {
    ui: Arc<AppUi>,
    sent: bool,
}

impl FinishGuard {
    fn new(ui: Arc<AppUi>) -> Self {
        Self { ui, sent: false }
    }

    fn finish(mut self, result: Result<Outcome, Failure>) {
        self.sent = true;
        self.ui.finish(result);
    }
}

impl Drop for FinishGuard {
    fn drop(&mut self) {
        if !self.sent {
            self.ui
                .finish(Err(Failure::other("operation ended unexpectedly")));
        }
    }
}

async fn run_request(
    settings: Settings,
    request: Request,
    ui: Arc<AppUi>,
    chat_rx: Option<tokio::sync::mpsc::UnboundedReceiver<ChatCommand>>,
    fetches: Arc<Fetches>,
) -> Result<Outcome, Failure> {
    match request {
        Request::Pair { code } => {
            let outcome = pair::pair_machines(
                &settings,
                pair::PairRequest {
                    code: code.map(|c| c.as_str().to_owned()),
                    announce: None,
                    name: None,
                    code_words: pairing::MIN_WORDS,
                    pairing_timeout: Some(PAIRING_TIMEOUT_SECS),
                },
            )
            .await
            .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::Paired {
                peer: Peer::from_core(&outcome.peer),
                confirmed: outcome.confirmed,
            })
        }
        Request::SendWithCode { path } => {
            let options = pairing::Options {
                pairing_timeout: Some(PAIRING_TIMEOUT_SECS),
                no_verify: false,
            };
            let sent = files::send_returning(
                &settings,
                &path,
                TRANSFER_TIMEOUT_SECS,
                false,
                pairing::MIN_WORDS,
                &options,
            )
            .await
            .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::SentWithCode {
                name: progress::safe_text(&sent.name),
                files: sent.files,
                bytes: sent.bytes,
            })
        }
        Request::SendToPeer { path, peer } => {
            identity::check_slot_name(&peer)
                .map_err(|error| classify_error(&settings, &error, None))?;
            let target = format!("peer:{peer}");
            let sent = peer_files::send_to_returning(
                &settings,
                &path,
                &target,
                &[],
                TRANSFER_TIMEOUT_SECS,
                false,
            )
            .await
            .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::SentToPeer {
                peer: sent.peer,
                name: sent.name,
                files: sent.files,
                bytes: sent.bytes,
                identical: sent.identical,
            })
        }
        Request::OfferToPeers { path, share } => {
            let offered = peer_files::offer_app(&settings, &path, share, TRANSFER_TIMEOUT_SECS)
                .await
                .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::OfferedToPeer {
                peer: offered.peer,
                name: offered.name,
                files: offered.files,
                bytes: offered.bytes,
                identical: offered.identical,
                share: offered.share,
            })
        }
        Request::ReceiveFromPeer { peer, folder } => {
            identity::check_slot_name(&peer)
                .map_err(|error| classify_error(&settings, &error, None))?;
            let (confirm_tx, mut confirm_rx) = tokio::sync::mpsc::channel::<ConfirmationRequest>(1);
            let ask_ui = Arc::clone(&ui);
            let forwarder = tokio::spawn(async move {
                while let Some(request) = confirm_rx.recv().await {
                    let accepted = ask_ui.ask_replace(request.existing).await.unwrap_or(false);
                    let _ = request.reply.send(accepted);
                }
            });
            let mut kept = None;
            let result = peer_files::receive_from_returning(
                &settings,
                &peer,
                &folder,
                files::ReceiveOptions {
                    max_bytes: DEFAULT_MAX_BYTES,
                    transfer_timeout: TRANSFER_TIMEOUT_SECS,
                    no_progress: false,
                    replacement: files::Replacement::Ask,
                    confirmation: Some((1, confirm_tx)),
                    hidden: false,
                },
                &mut kept,
            )
            .await;
            forwarder.abort();
            let kept = kept.map(|(partial, bytes)| {
                remember_fetch(&fetches, fetch_key(&peer, &folder), partial);
                bytes
            });
            let received = result.map_err(|error| classify_error(&settings, &error, kept))?;
            let folder = std::path::absolute(&folder).unwrap_or(folder);
            let path = match received.tops.as_slice() {
                [top] => folder.join(top),
                _ => folder.clone(),
            };
            let names = received
                .tops
                .iter()
                .map(|name| progress::safe_text(name))
                .collect();
            Ok(Outcome::ReceivedFromPeer {
                peer: received.peer,
                names,
                folder,
                path,
                files: received.files,
                bytes: received.bytes,
                identical: received.identical,
            })
        }
        Request::ReceiveWithCode { code, folder } => {
            let pairing_options = pairing::Options {
                pairing_timeout: Some(PAIRING_TIMEOUT_SECS),
                no_verify: false,
            };
            let (confirm_tx, mut confirm_rx) = tokio::sync::mpsc::channel::<ConfirmationRequest>(1);
            let ask_ui = Arc::clone(&ui);
            let forwarder = tokio::spawn(async move {
                while let Some(request) = confirm_rx.recv().await {
                    let accepted = ask_ui.ask_replace(request.existing).await.unwrap_or(false);
                    let _ = request.reply.send(accepted);
                }
            });
            let mut kept = None;
            let result = files::receive_with_kept(
                &settings,
                files::ReceiveTarget::Code {
                    code: code.as_str(),
                    pairing: &pairing_options,
                },
                &folder,
                files::ReceiveOptions {
                    max_bytes: DEFAULT_MAX_BYTES,
                    transfer_timeout: TRANSFER_TIMEOUT_SECS,
                    no_progress: false,
                    replacement: files::Replacement::Ask,
                    confirmation: Some((1, confirm_tx)),
                    hidden: false,
                },
                None,
                Some(&mut kept),
            )
            .await;
            forwarder.abort();
            let received = result.map_err(|error| classify_error(&settings, &error, kept))?;
            let folder = std::path::absolute(&folder).unwrap_or(folder);
            let path = match received.tops.as_slice() {
                [top] => folder.join(top),
                _ => folder.clone(),
            };
            let names = received
                .tops
                .iter()
                .map(|name| progress::safe_text(name))
                .collect();
            Ok(Outcome::Received {
                names,
                folder,
                path,
                files: received.files,
                bytes: received.bytes,
            })
        }
        Request::Inbox { folder } => {
            let serve = slot::Serve {
                slot: Some(""),
                allow: &[],
                port: None,
                peers_only: false,
            };
            peer_files::inbox(
                &settings,
                peer_files::InboxOptions {
                    serve,
                    once: false,
                    output: &folder,
                    max_bytes: INBOX_MAX_BYTES,
                    transfer_timeout: TRANSFER_TIMEOUT_SECS,
                    no_progress: false,
                    hidden: false,
                },
            )
            .await
            .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::InboxStopped)
        }
        Request::RelayCheck => {
            let checked = network::relay_check_returning(&settings)
                .await
                .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::RelayChecked(checked))
        }
        Request::PingServe => {
            ping::serve_app(&settings)
                .await
                .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::PingStopped)
        }
        Request::PingConnect { peer, count } => {
            identity::check_slot_name(&peer)
                .map_err(|error| classify_error(&settings, &error, None))?;
            let samples = ping::connect_app(&settings, &peer, count)
                .await
                .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::PingDone { peer, samples })
        }
        Request::BenchServe => {
            bench::serve_app(&settings)
                .await
                .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::BenchStopped)
        }
        Request::BenchConnect {
            peer,
            direction,
            size,
        } => {
            identity::check_slot_name(&peer)
                .map_err(|error| classify_error(&settings, &error, None))?;
            let results = bench::connect_app(&settings, &peer, direction, size)
                .await
                .map_err(|error| classify_error(&settings, &error, None))?;
            Ok(Outcome::BenchDone { peer, results })
        }
        Request::ChatServe { peers_only } => {
            let rx = chat_rx.ok_or_else(|| Failure::other("missing chat command channel"))?;
            chat::serve_app(&settings, peers_only, rx)
                .await
                .map_err(|error| classify_error(&settings, &error, None))
        }
        Request::ChatConnectCode { code } => {
            let rx = chat_rx.ok_or_else(|| Failure::other("missing chat command channel"))?;
            chat::connect_code_app(&settings, code.as_str(), rx)
                .await
                .map_err(|error| classify_error(&settings, &error, None))
        }
        Request::ChatConnectPeer { peer } => {
            identity::check_slot_name(&peer)
                .map_err(|error| classify_error(&settings, &error, None))?;
            let rx = chat_rx.ok_or_else(|| Failure::other("missing chat command channel"))?;
            chat::connect_peer_app(&settings, &peer, rx)
                .await
                .map_err(|error| classify_error(&settings, &error, None))
        }
    }
}

/// Finds a marker error whether it was attached with `context` or is the source
/// of another error: the chain of an [`anyhow::Error`] hides the type of contexts.
pub(crate) fn find_marker<T>(error: &anyhow::Error) -> Option<&T>
where
    T: fmt::Debug + fmt::Display + std::error::Error + Send + Sync + 'static,
{
    error
        .downcast_ref::<T>()
        .or_else(|| error.chain().find_map(|cause| cause.downcast_ref::<T>()))
}

pub(crate) fn marked<T>(error: &anyhow::Error) -> bool
where
    T: fmt::Debug + fmt::Display + std::error::Error + Send + Sync + 'static,
{
    find_marker::<T>(error).is_some()
}

fn classify_error(settings: &Settings, error: &anyhow::Error, kept: Option<u64>) -> Failure {
    let details = progress::safe_text(&settings.redact(format!("{error:#}")));
    let kind = if marked::<Stopped>(error)
        || marked::<PassphraseCancelled>(error)
        || marked::<pairing::NumberCancelled>(error)
    {
        FailureKind::Stopped { kept }
    } else if marked::<identity::WrongPassphrase>(error) {
        FailureKind::Passphrase
    } else if marked::<identity::SlotBusy>(error) {
        FailureKind::SlotBusy
    } else if marked::<pairing::NoAnswer>(error) {
        FailureKind::NoAnswer
    } else if marked::<pairing::CodeExpired>(error) {
        FailureKind::CodeExpired
    } else if marked::<pairing::WrongCode>(error) {
        FailureKind::WrongCode
    } else if marked::<pairing::NumberRefused>(error) {
        FailureKind::NumberRefused
    } else if marked::<pairing::NumberSkipped>(error) {
        FailureKind::NumberSkipped
    } else if marked::<pairing::Mismatch>(error) {
        FailureKind::CodeMismatch
    } else if marked::<pairing::PeerClosed>(error) {
        FailureKind::OtherStopped
    } else if let Some(declined) = find_marker::<pairing::NameDeclined>(error) {
        if declined.here {
            FailureKind::Stopped { kept }
        } else {
            FailureKind::OtherStopped
        }
    } else if marked::<pairing::Interrupted>(error) {
        FailureKind::PairingInterrupted
    } else if marked::<files::NotReceived>(error) {
        FailureKind::NotReceived
    } else if let Some(refusal) = find_marker::<files::Refusal>(error) {
        match refusal {
            files::Refusal::TooLarge => FailureKind::TooLarge,
            files::Refusal::Exists => FailureKind::Destination,
            files::Refusal::HiddenNames => FailureKind::NamesRefused { hidden: true },
            files::Refusal::UnsafeNames => FailureKind::NamesRefused { hidden: false },
            files::Refusal::Identical => FailureKind::Other,
        }
    } else if let Some(destination) = find_marker::<files::DestinationError>(error) {
        if destination.code_used {
            FailureKind::DestinationCodeUsed
        } else {
            FailureKind::Destination
        }
    } else if marked::<files::SenderStopped>(error) {
        FailureKind::SenderStopped
    } else if marked::<files::TransferTimedOut>(error) {
        FailureKind::TimedOut { kept }
    } else if let Some(not_receiving) = find_marker::<peer_files::PeerNotReceiving>(error) {
        FailureKind::PeerNotReceiving {
            peer: not_receiving.peer.clone(),
        }
    } else if let Some(unavailable) = find_marker::<slot::Unavailable>(error) {
        FailureKind::PeerUnavailable {
            peer: unavailable.peer.clone(),
        }
    } else if let Some(refused) = find_marker::<peer_files::PeerRefused>(error) {
        FailureKind::PeerRefused {
            peer: refused.peer.clone(),
            reason: refused.reason.to_app(),
        }
    } else if let Some(busy) = find_marker::<chat::ChatBusy>(error) {
        FailureKind::PeerRefused {
            peer: busy.peer.clone(),
            reason: PeerRefusal::Busy,
        }
    } else if let Some(not_paired) = find_marker::<slot::NotPaired>(error) {
        FailureKind::NotPaired {
            peer: not_paired.peer.clone(),
        }
    } else if let Some(unknown) = find_marker::<peer_files::OutcomeUnknown>(error) {
        FailureKind::OutcomeUnknown {
            peer: unknown.peer.clone(),
        }
    } else if marked::<files::Lost>(error)
        || marked::<files::Unreachable>(error)
        || marked::<chat::ChatLost>(error)
    {
        FailureKind::Lost { kept }
    } else if marked::<network::Offline>(error) {
        FailureKind::Offline
    } else {
        FailureKind::Other
    };
    Failure { kind, details }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn code_parses_normalizes_hides_debug_and_rejects_bad_input_without_echoing() {
        let code = Code::parse("  Code: Abacus ABDOMEN abdominal abide abiding ability ").unwrap();
        assert_eq!(
            code.words(),
            [
                "abacus",
                "abdomen",
                "abdominal",
                "abide",
                "abiding",
                "ability"
            ]
        );
        let lower = Code::parse("code: abacus abdomen abdominal abide abiding ability").unwrap();
        assert_eq!(code, lower);
        assert_eq!(
            code.as_str(),
            "abacus-abdomen-abdominal-abide-abiding-ability"
        );
        let debug = format!("{code:?}");
        assert!(!debug.contains("abacus"), "{debug}");
        assert!(debug.contains("REDACTED"), "{debug}");

        let error = Code::parse("abacus-abdomen-abdominal-abide-abiding-secretword").unwrap_err();
        assert!(!error.details.contains("secretword"), "{}", error.details);
    }

    #[test]
    fn secret_hides_value_in_debug() {
        let secret = Secret::new("correct-horse-battery".into());
        let debug = format!("{secret:?}");
        assert!(!debug.contains("correct"), "{debug}");
        assert!(debug.contains("REDACTED"), "{debug}");
    }

    #[test]
    fn reply_cancels_when_dropped_or_cancelled() {
        let rt = test_runtime();
        rt.block_on(async {
            let (tx, rx) = oneshot::channel::<Option<bool>>();
            let reply = Reply::new(tx);
            drop(reply);
            assert_eq!(rx.await.unwrap(), None);

            let (tx, rx) = oneshot::channel::<Option<bool>>();
            Reply::new(tx).cancel();
            assert_eq!(rx.await.unwrap(), None);

            let (tx, rx) = oneshot::channel::<Option<bool>>();
            Reply::new(tx).answer(true);
            assert_eq!(rx.await.unwrap(), Some(true));
        });
    }

    #[test]
    fn app_ui_guarantees_finished_is_last_and_once() {
        let seen = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let sink = Arc::clone(&seen);
        let ui = AppUi::new(move |event| {
            let tag = match event {
                Event::Step(_) => "step",
                Event::Code(_) => "code",
                Event::Progress { .. } => "progress",
                Event::Ask(_) => "ask",
                Event::Incoming(_) => "incoming",
                Event::Warning(_) => "warning",
                Event::Diagnostic(_) => "diagnostic",
                Event::Chat(_) => "chat",
                Event::Finished(_) => "finished",
            };
            sink.lock().unwrap().push(tag);
        });
        ui.step(Step::Preparing);
        ui.progress(10, 100, true);
        ui.finish(Ok(Outcome::InboxStopped));
        // Any event after Finished must be ignored, including a second Finished.
        ui.step(Step::Publishing);
        ui.progress(100, 100, true);
        ui.warning(Warning::CodeNotVisible);
        ui.diagnostic(DiagnosticEvent::PingSample(PingSample {
            seq: 1,
            rtt_ms: 1.0,
            route: "direct".into(),
            carrier: "UDP".into(),
        }));
        ui.finish(Err(Failure::other("duplicate")));
        let seen = seen.lock().unwrap();
        assert_eq!(*seen, ["step", "progress", "finished"]);
    }

    #[test]
    fn questions_accept_refuse_drop_and_stop_cleanly() {
        let rt = test_runtime();
        rt.block_on(async {
            // 1. Number: accepted, cancelled, dropped, stopped while open.
            for mode in ["accept", "cancel", "drop", "stop"] {
                let ui = AppUi::new(move |event| {
                    if let Event::Ask(Question::Number { mine, reply, .. }) = event {
                        assert_eq!(mine, "123 456");
                        match mode {
                            "accept" => reply.answer("654 321".into()),
                            "cancel" => reply.cancel(),
                            "drop" => drop(reply),
                            "stop" => std::mem::forget(reply),
                            _ => unreachable!(),
                        }
                    }
                });
                if mode == "stop" {
                    let stopper = Arc::clone(&ui);
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        stopper.request_stop();
                    });
                }
                let result = ui.ask_number("123 456".into(), 3).await;
                match mode {
                    "accept" => assert_eq!(result.unwrap(), Some("654 321".into())),
                    "cancel" | "drop" => assert_eq!(result.unwrap(), None),
                    "stop" => assert!(result.unwrap_err().is::<Stopped>()),
                    _ => unreachable!(),
                }
            }

            // 2. PeerName: accepted, cancelled, dropped, stopped while open.
            for mode in ["accept", "cancel", "drop", "stop"] {
                let ui = AppUi::new(move |event| {
                    if let Event::Ask(Question::PeerName { reply, .. }) = event {
                        match mode {
                            "accept" => reply.answer("nas-2".into()),
                            "cancel" => reply.cancel(),
                            "drop" => drop(reply),
                            "stop" => std::mem::forget(reply),
                            _ => unreachable!(),
                        }
                    }
                });
                if mode == "stop" {
                    let stopper = Arc::clone(&ui);
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        stopper.request_stop();
                    });
                }
                let result = ui
                    .ask_peer_name(
                        PeerNameIssue::Taken {
                            name: "nas".into(),
                            machine: "abcd…wxyz".into(),
                        },
                        "taken".into(),
                    )
                    .await;
                match mode {
                    "accept" => assert_eq!(result.unwrap(), Some("nas-2".into())),
                    "cancel" | "drop" => assert_eq!(result.unwrap(), None),
                    "stop" => assert!(result.unwrap_err().is::<Stopped>()),
                    _ => unreachable!(),
                }
            }

            // 3. Replace: accepted, refused, dropped, stopped while open.
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("a.txt"), b"old").unwrap();
            let existing = crate::publication::existing(dir.path(), ["a.txt"].into_iter()).unwrap();
            for mode in ["accept", "refuse", "drop", "stop"] {
                let ui = AppUi::new(move |event| {
                    if let Event::Ask(Question::Replace {
                        replaced, reply, ..
                    }) = event
                    {
                        assert_eq!(replaced, [PathBuf::from("a.txt")]);
                        match mode {
                            "accept" => reply.answer(true),
                            "refuse" => reply.answer(false),
                            "drop" => drop(reply),
                            "stop" => std::mem::forget(reply),
                            _ => unreachable!(),
                        }
                    }
                });
                if mode == "stop" {
                    let stopper = Arc::clone(&ui);
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        stopper.request_stop();
                    });
                }
                let result = ui.ask_replace(existing.clone()).await;
                match mode {
                    "accept" => assert!(result.unwrap()),
                    "refuse" | "drop" => assert!(!result.unwrap()),
                    "stop" => assert!(result.unwrap_err().is::<Stopped>()),
                    _ => unreachable!(),
                }
            }

            // 4. Passphrase: accepted, cancelled, dropped, stopped while open.
            for mode in ["accept", "cancel", "drop", "stop"] {
                let ui = AppUi::new(move |event| {
                    if let Event::Ask(Question::Passphrase {
                        wrong_before,
                        reply,
                    }) = event
                    {
                        assert!(wrong_before);
                        match mode {
                            "accept" => reply.answer(Secret::new("open-sesame".into())),
                            "cancel" => reply.cancel(),
                            "drop" => drop(reply),
                            "stop" => std::mem::forget(reply),
                            _ => unreachable!(),
                        }
                    }
                });
                if mode == "stop" {
                    let stopper = Arc::clone(&ui);
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        stopper.request_stop();
                    });
                }
                let ui_call = Arc::clone(&ui);
                let result =
                    tokio::task::spawn_blocking(move || ui_call.ask_passphrase_blocking(true))
                        .await
                        .unwrap();
                match mode {
                    "accept" => assert_eq!(&*result.unwrap(), "open-sesame"),
                    "cancel" | "drop" => assert!(result.unwrap_err().is::<PassphraseCancelled>()),
                    "stop" => assert!(result.unwrap_err().is::<Stopped>()),
                    _ => unreachable!(),
                }
            }
        });
    }

    #[test]
    fn number_event_never_contains_the_other_number_and_three_errors_fail() {
        let rt = test_runtime();
        rt.block_on(async {
            let attempts = Arc::new(AtomicUsize::new(0));
            let seen_left = Arc::new(Mutex::new(Vec::new()));
            let leaked = Arc::new(AtomicBool::new(false));
            let attempts_c = Arc::clone(&attempts);
            let seen_left_c = Arc::clone(&seen_left);
            let leaked_c = Arc::clone(&leaked);
            let ui = Ui::App(AppUi::new(move |event| {
                let debug = format!("{event:?}");
                if debug.contains("999 888")
                    || debug.contains("999888")
                    || debug.contains("111 222")
                    || debug.contains("111222")
                {
                    leaked_c.store(true, Ordering::SeqCst);
                }
                if let Event::Ask(Question::Number {
                    mine,
                    attempts_left,
                    reply,
                }) = event
                {
                    assert_eq!(mine, "111 222");
                    seen_left_c.lock().unwrap().push(attempts_left);
                    attempts_c.fetch_add(1, Ordering::SeqCst);
                    reply.answer("000 000".into());
                }
            }));
            let ok = crate::pairing::session_confirm_for_test(ui, "111 222", "999 888")
                .await
                .unwrap();
            assert!(!ok);
            assert_eq!(attempts.load(Ordering::SeqCst), 3);
            assert_eq!(*seen_left.lock().unwrap(), [3, 2, 1]);
            assert!(!leaked.load(Ordering::SeqCst));
        });
    }

    #[test]
    fn cancelling_the_number_is_not_a_wrong_number() {
        test_runtime().block_on(async {
            for answer in [None, Some("  ")] {
                let ui = Ui::App(AppUi::new(move |event| {
                    if let Event::Ask(Question::Number { reply, .. }) = event {
                        match answer {
                            Some(text) => reply.answer(text.into()),
                            None => reply.cancel(),
                        }
                    }
                }));
                let error = crate::pairing::session_confirm_for_test(ui, "111 222", "999 888")
                    .await
                    .unwrap_err();
                assert!(error.is::<pairing::NumberCancelled>(), "{error}");
            }
        });
    }

    #[test]
    fn machine_peers_passphrase_and_redacted_log_capture_work() {
        let _console = progress::CONSOLE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        identity::tests::with_home(|dir| {
            identity::clear_decrypted_cache();
            identity::clear_passphrase_provider();
            let rt = test_runtime();
            let config_path = dir.join("relay.toml");
            let secret_token = "tok-super-secret-value-42";
            std::fs::write(
                &config_path,
                format!(
                    "[relay]\nurl = \"https://relay.example\"\n[access]\nshared_token = \"{secret_token}\"\n"
                ),
            )
            .unwrap();
            let toolbox = Toolbox::open(Some(config_path), rt.handle().clone()).unwrap();
            assert_eq!(
                toolbox.relay(),
                RelayInfo::Custom("https://relay.example/".into())
            );
            // Unprotected machine loads and renames cleanly.
            let machine = rt.block_on(toolbox.machine()).unwrap();
            assert!(!machine.protected);
            rt.block_on(toolbox.rename_machine("workstation".into()))
                .unwrap();
            assert_eq!(rt.block_on(toolbox.machine()).unwrap().name, "workstation");
            assert!(rt.block_on(toolbox.peers()).unwrap().is_empty());

            // Protect the identity and test wrong passphrase -> wrong_before=true -> right passphrase.
            identity::clear_passphrase_provider();
            *identity::TEST_PASSPHRASES.lock().unwrap() = vec!["my-secret-pass", "my-secret-pass"];
            identity::Identity::protect().unwrap();
            identity::clear_decrypted_cache();

            let seen_wrong_flags = Arc::new(Mutex::new(Vec::new()));
            let flags = Arc::clone(&seen_wrong_flags);
            let answers = Arc::new(Mutex::new(VecDeque::from([
                Some("wrong-pass"),
                None, // cancel
                Some("my-secret-pass"),
            ])));
            Toolbox::set_passphrase_handler(move |prompt| {
                flags.lock().unwrap().push(prompt.wrong_before);
                match answers.lock().unwrap().pop_front().flatten() {
                    Some(text) => prompt.reply.answer(Secret::new(text.into())),
                    None => prompt.reply.cancel(),
                }
            });

            // 1. Wrong passphrase -> FailureKind::Passphrase, passphrase not in details or logs.
            let err = rt.block_on(toolbox.machine()).unwrap_err();
            assert_eq!(err.kind, FailureKind::Passphrase);
            assert!(!err.details.contains("wrong-pass"));
            assert!(!err.details.contains("my-secret-pass"));

            // 2. Cancelled -> FailureKind::Stopped, saw wrong_before == true.
            let err = rt.block_on(toolbox.machine()).unwrap_err();
            assert_eq!(err.kind, FailureKind::Stopped { kept: None });

            // 3. Correct passphrase -> succeeds and caches key.
            let machine = rt.block_on(toolbox.machine()).unwrap();
            assert!(machine.protected);
            // A cancelled prompt does not make the next one repeat the old mistake.
            assert_eq!(*seen_wrong_flags.lock().unwrap(), [false, true, false]);

            // Captured log redacts relay tokens and holds no passphrase.
            note!("relay header Bearer {secret_token}");
            let logs = toolbox.recent_logs().join("\n");
            assert!(logs.contains("[REDACTED]"), "{logs}");
            assert!(!logs.contains(secret_token), "{logs}");
            assert!(!logs.contains("my-secret-pass"), "{logs}");
            assert!(!logs.contains("wrong-pass"), "{logs}");

            identity::clear_passphrase_provider();
            identity::clear_decrypted_cache();
            progress::detach_console();
        });
    }

    #[test]
    fn discard_removes_partial_directory_for_code() {
        let _console = progress::CONSOLE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let rt = test_runtime();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("downloads");
        std::fs::create_dir(&folder).unwrap();
        let code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
        let id = format!("code:{}", code.as_str());
        let partial = Partial::open(&folder, &id).unwrap();
        partial
            .save("ticket", &iroh::SecretKey::from_bytes(&[7; 32]))
            .unwrap();
        partial.downloading();
        let partial_dir = partial.path().to_owned();
        drop(partial);
        assert!(partial_dir.exists());

        let toolbox = Toolbox::open(None, rt.handle().clone()).unwrap();
        rt.block_on(toolbox.discard(&code, &folder)).unwrap();
        assert!(!partial_dir.exists());
        // Discarding again when already absent succeeds.
        rt.block_on(toolbox.discard(&code, &folder)).unwrap();
        progress::detach_console();
    }

    #[test]
    fn discard_fetch_removes_only_what_fetches_of_that_peer_and_folder_kept() {
        let _console = progress::CONSOLE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let rt = test_runtime();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("downloads");
        std::fs::create_dir(&folder).unwrap();
        let toolbox = Toolbox::open(None, rt.handle().clone()).unwrap();
        let machine = iroh::SecretKey::from_bytes(&[7; 32]).public();
        let keep = |offer: &str| {
            let target = Partial::peer_target(&machine, offer, &folder);
            let partial = Partial::open_peer(&folder, &target, "fetch again").unwrap();
            partial.downloading();
            let path = partial.path().to_owned();
            let kept = files::KeptPartial {
                parent: folder.clone(),
                target,
            };
            (path, kept)
        };
        let (first, first_kept) = keep("first");
        let (second, second_kept) = keep("second");
        let (other, other_kept) = keep("other");
        // Left by another process: no fetch of this one is known to have kept it.
        let (unknown, _) = keep("unknown");
        for kept in [&first_kept, &first_kept, &second_kept] {
            remember_fetch(&toolbox.fetches, fetch_key("nas", &folder), kept.clone());
        }
        remember_fetch(&toolbox.fetches, fetch_key("laptop", &folder), other_kept);

        rt.block_on(toolbox.discard_fetch("nas", dir.path()))
            .unwrap();
        assert!(first.exists() && second.exists());
        rt.block_on(toolbox.discard_fetch("nas", &folder)).unwrap();
        assert!(!first.exists() && !second.exists());
        assert!(other.exists() && unknown.exists());
        // Nothing is left to discard, which is not an error.
        rt.block_on(toolbox.discard_fetch("nas", &folder)).unwrap();
        rt.block_on(toolbox.discard_fetch("laptop", &folder))
            .unwrap();
        assert!(!other.exists() && unknown.exists());

        // A fetch that is using the data again keeps it, and it stays known.
        let (busy, busy_kept) = keep("busy");
        let using = Partial::open_peer(&folder, &busy_kept.target, "fetch again").unwrap();
        remember_fetch(&toolbox.fetches, fetch_key("nas", &folder), busy_kept);
        assert!(rt.block_on(toolbox.discard_fetch("nas", &folder)).is_err());
        assert!(busy.exists());
        drop(using);
        rt.block_on(toolbox.discard_fetch("nas", &folder)).unwrap();
        assert!(!busy.exists());
        progress::detach_console();
    }

    #[test]
    fn classify_error_maps_all_core_failure_kinds_and_redacts_tokens() {
        let settings = Settings {
            relay: Some("https://relay.example/".parse().unwrap()),
            token: Some("tok-secret-99".into()),
            timeout: Duration::from_secs(5),
            relay_only: false,
            direct_only: false,
            no_hints: true,
            ui: Ui::Terminal,
        };
        let check = |err: anyhow::Error, kept: Option<u64>| classify_error(&settings, &err, kept);
        assert_eq!(
            check(Stopped.into(), Some(4096)).kind,
            FailureKind::Stopped { kept: Some(4096) }
        );
        assert_eq!(
            check(PassphraseCancelled.into(), None).kind,
            FailureKind::Stopped { kept: None }
        );
        assert_eq!(
            check(identity::WrongPassphrase.into(), None).kind,
            FailureKind::Passphrase
        );
        assert_eq!(
            check(pairing::WrongCode.into(), None).kind,
            FailureKind::WrongCode
        );
        assert_eq!(
            check(pairing::NumberRefused("no").into(), None).kind,
            FailureKind::NumberRefused
        );
        assert_eq!(
            check(pairing::NumberSkipped("skip").into(), None).kind,
            FailureKind::NumberSkipped
        );
        assert_eq!(
            check(files::Refusal::TooLarge.into(), None).kind,
            FailureKind::TooLarge
        );
        assert_eq!(
            check(files::Refusal::Exists.into(), None).kind,
            FailureKind::Destination
        );
        assert_eq!(
            check(files::Lost.into(), Some(1024)).kind,
            FailureKind::Lost { kept: Some(1024) }
        );
        assert_eq!(
            check(
                anyhow::anyhow!("read failed").context(files::Lost),
                Some(512)
            )
            .kind,
            FailureKind::Lost { kept: Some(512) }
        );
        assert_eq!(
            check(files::TransferTimedOut::RECEPTION.into(), Some(2048)).kind,
            FailureKind::TimedOut { kept: Some(2048) }
        );
        // Senders attach it as context to the elapsed deadline.
        for error in [
            anyhow::anyhow!("deadline has elapsed")
                .context(files::TransferTimedOut("too long".into())),
            anyhow::anyhow!("deadline has elapsed")
                .context(files::TransferTimedOut("too long".into()))
                .context("file transfer to nas timed out"),
        ] {
            assert_eq!(
                check(error, None).kind,
                FailureKind::TimedOut { kept: None }
            );
        }
        assert_eq!(
            check(files::SenderStopped.into(), None).kind,
            FailureKind::SenderStopped
        );
        // A marker attached as context hides its type from the error chain.
        let unreachable = anyhow::anyhow!("timed out").context(files::Unreachable);
        assert_eq!(
            check(unreachable, Some(512)).kind,
            FailureKind::Lost { kept: Some(512) }
        );
        let nested = anyhow::anyhow!("timed out")
            .context(files::Unreachable)
            .context("receiving");
        assert_eq!(
            check(nested, Some(7)).kind,
            FailureKind::Lost { kept: Some(7) }
        );
        assert_eq!(
            check(pairing::NumberCancelled.into(), None).kind,
            FailureKind::Stopped { kept: None }
        );
        assert_eq!(
            check(
                anyhow::anyhow!("deadline has elapsed").context(pairing::CodeExpired),
                None
            )
            .kind,
            FailureKind::CodeExpired
        );
        assert_eq!(
            check(pairing::Mismatch("other command".into()).into(), None).kind,
            FailureKind::CodeMismatch
        );
        assert_eq!(
            check(
                anyhow::anyhow!("closed by peer: 0").context(pairing::PeerClosed),
                None
            )
            .kind,
            FailureKind::OtherStopped
        );
        // The same text with another marker is a lost network, not a person.
        assert_eq!(
            check(
                anyhow::anyhow!("timed out")
                    .context(pairing::Interrupted("pairing connection closed")),
                None
            )
            .kind,
            FailureKind::PairingInterrupted
        );
        for (here, kind) in [
            (true, FailureKind::Stopped { kept: None }),
            (false, FailureKind::OtherStopped),
        ] {
            let message = "name taken";
            assert_eq!(
                check(pairing::NameDeclined { here, message }.into(), None).kind,
                kind
            );
        }
        assert_eq!(
            check(files::NotReceived.into(), None).kind,
            FailureKind::NotReceived
        );
        for (refusal, hidden) in [
            (files::Refusal::HiddenNames, true),
            (files::Refusal::UnsafeNames, false),
        ] {
            assert_eq!(
                check(anyhow::anyhow!("a name").context(refusal), None).kind,
                FailureKind::NamesRefused { hidden }
            );
        }
        let with_token = check(anyhow::anyhow!("relay refused tok-secret-99"), None);
        assert_eq!(with_token.kind, FailureKind::Other);
        assert!(!with_token.details.contains("tok-secret-99"));
        assert!(with_token.details.contains("[REDACTED]"));
    }

    #[test]
    fn toolbox_open_rejects_current_thread_runtime_and_send_to_peer_rejects_slot_injection() {
        let _console = progress::CONSOLE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let single = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(Toolbox::open(None, single.handle().clone()).is_err());

        let rt = test_runtime();
        let toolbox = Toolbox::open(None, rt.handle().clone()).unwrap();
        for request in [
            Request::SendToPeer {
                path: PathBuf::from("unused"),
                peer: "nas/other".into(),
            },
            Request::PingConnect {
                peer: "nas/other".into(),
                count: 3,
            },
            Request::BenchConnect {
                peer: "nas/other".into(),
                direction: BenchDirection::Both,
                size: 4 * 1024 * 1024,
            },
            Request::ChatConnectPeer {
                peer: "nas/other".into(),
            },
            Request::ReceiveFromPeer {
                peer: "nas/other".into(),
                folder: PathBuf::from("."),
            },
        ] {
            let (tx, rx) = std::sync::mpsc::channel();
            let _job = toolbox.start(request, move |event| {
                if let Event::Finished(result) = event {
                    let _ = tx.send(result);
                }
            });
            let err = rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap_err();
            assert_eq!(err.kind, FailureKind::Other);
        }
        identity::clear_passphrase_provider();
        progress::detach_console();
    }
}
