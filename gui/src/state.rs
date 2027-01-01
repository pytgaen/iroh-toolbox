//! Pure application state and transitions for `iroh-toolbox-gui`.
//!
//! Strictly toolkit-free and network-free: imports only `iroh_toolbox::app`,
//! `crate::errors`, `crate::settings`, and `crate::text`. Every transition
//! returns [`Effect`]s executed by the host shell.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use iroh_toolbox::app::{
    self, BenchDirection, BenchResult, ChatAdmission, ChatCommand, ChatEvent, ChatOfferStatus,
    Code, DiagnosticEvent, Event, Failure, FailureKind, Incoming, IncomingStatus, Machine, Outcome,
    PassphrasePrompt, Peer, PeerNameIssue, PingSample, Question, RelayCheckResult, RelayInfo,
    Reply, Request, Secret, Step, Warning,
};

use crate::errors::{
    ErrorAction, ErrorNotice, describe_failure, incoming_refusal_reason, peer_name_issue_message,
};
use crate::settings::{self, GuiSettings};
use crate::text;

/// Pairing and code countdown duration matching CLI default (300 seconds).
pub const CODE_TIMEOUT_SECS: f64 = 300.0;
/// Maximum time to wait for running jobs to stop cleanly before closing the window.
pub const QUIT_TIMEOUT_SECS: f64 = 5.0;

/// Unique identifier for a running or finished operation in the UI.
pub type JobId = u64;

/// Startup loading status for local identity and peer book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadState {
    Loading,
    Ready,
    Failed(ErrorNotice),
}

/// Top-level navigation section in the desktop window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MainTab {
    #[default]
    Chat,
    Files,
    Machines,
    Diagnostics,
}

impl MainTab {
    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Files,
            2 => Self::Machines,
            3 => Self::Diagnostics,
            _ => Self::Chat,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileMode {
    #[default]
    Send,
    Receive,
    Share,
    Fetch,
}

#[derive(Clone, Debug, Default)]
pub struct FilesState {
    pub mode: FileMode,
    pub item: Option<PathBuf>,
    pub target: Option<String>,
    pub keep_sharing: bool,
    pub source: Option<String>,
    pub folder: Option<PathBuf>,
    pub code_error: Option<String>,
    pub folder_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diagnostic {
    Ping,
    Bench,
}

/// Lifecycle of a one-shot relay connectivity check.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum RelayCheckState {
    #[default]
    Idle,
    Running {
        job_id: JobId,
        stopping: bool,
    },
    Done(RelayCheckResult),
    Error {
        notice: ErrorNotice,
        details_expanded: bool,
    },
}

/// Lifecycle of a local paired-machines-only diagnostic server (`ping serve` or `bench serve`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiagServerStatus {
    #[default]
    Off,
    Starting {
        job_id: JobId,
    },
    Waiting {
        job_id: JobId,
    },
    Busy {
        job_id: JobId,
    },
    Stopping {
        job_id: JobId,
    },
    Error {
        notice: ErrorNotice,
        details_expanded: bool,
    },
}

impl DiagServerStatus {
    pub fn job_id(&self) -> Option<JobId> {
        match self {
            Self::Starting { job_id }
            | Self::Waiting { job_id }
            | Self::Busy { job_id }
            | Self::Stopping { job_id } => Some(*job_id),
            Self::Off | Self::Error { .. } => None,
        }
    }

    pub fn is_switch_on(&self) -> bool {
        matches!(
            self,
            Self::Starting { .. } | Self::Waiting { .. } | Self::Busy { .. }
        )
    }

    pub fn is_stopping(&self) -> bool {
        matches!(self, Self::Stopping { .. })
    }
}

/// Lifecycle of a client ping run against a paired machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PingRunState {
    #[default]
    Idle,
    Running {
        job_id: JobId,
        peer: String,
        step: Step,
        samples: Vec<PingSample>,
        stopping: bool,
    },
    Done {
        peer: String,
        samples: Vec<PingSample>,
    },
    Error {
        peer: String,
        notice: ErrorNotice,
        details_expanded: bool,
    },
}

/// Live throughput progress snapshot during a benchmark run.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchLivePhase {
    pub direction: BenchDirection,
    pub done: u64,
    pub total: u64,
    pub mbps: f64,
    pub route: String,
}

/// Lifecycle of a client throughput benchmark run against a paired machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum BenchRunState {
    #[default]
    Idle,
    Running {
        job_id: JobId,
        peer: String,
        step: Step,
        live: Option<BenchLivePhase>,
        stopping: bool,
    },
    Done {
        peer: String,
        results: Vec<BenchResult>,
    },
    Error {
        peer: String,
        notice: ErrorNotice,
        details_expanded: bool,
    },
}

/// State of the Diagnostics & Benchmarks tab. Servers always start `Off` on launch.
#[derive(Clone, Debug)]
pub struct DiagnosticsState {
    ping_reminded: bool,
    bench_reminded: bool,
    pub relay: RelayCheckState,
    pub selected_peer: Option<String>,
    pub ping_count: u64,
    pub ping_server: DiagServerStatus,
    pub ping_run: PingRunState,
    pub bench_direction: BenchDirection,
    pub bench_size: u64,
    pub bench_server: DiagServerStatus,
    pub bench_run: BenchRunState,
}

impl Default for DiagnosticsState {
    fn default() -> Self {
        Self {
            ping_reminded: false,
            bench_reminded: false,
            relay: RelayCheckState::Idle,
            selected_peer: None,
            ping_count: 5,
            ping_server: DiagServerStatus::Off,
            ping_run: PingRunState::Idle,
            bench_direction: BenchDirection::Both,
            bench_size: 16 * 1024 * 1024,
            bench_server: DiagServerStatus::Off,
            bench_run: BenchRunState::Idle,
        }
    }
}

impl DiagnosticsState {
    pub fn owns_job(&self, id: JobId) -> bool {
        matches!(self.relay, RelayCheckState::Running { job_id, .. } if job_id == id)
            || self.ping_server.job_id() == Some(id)
            || matches!(self.ping_run, PingRunState::Running { job_id, .. } if job_id == id)
            || self.bench_server.job_id() == Some(id)
            || matches!(self.bench_run, BenchRunState::Running { job_id, .. } if job_id == id)
    }

    pub fn has_any_live_job(&self) -> bool {
        matches!(self.relay, RelayCheckState::Running { .. })
            || self.ping_server.job_id().is_some()
            || matches!(self.ping_run, PingRunState::Running { .. })
            || self.bench_server.job_id().is_some()
            || matches!(self.bench_run, BenchRunState::Running { .. })
    }

    fn sync_selected_peer(&mut self, peers: &[Peer]) {
        let valid = self
            .selected_peer
            .as_ref()
            .is_some_and(|name| peers.iter().any(|p| p.name == *name));
        if !valid {
            self.selected_peer = peers.first().map(|p| p.name.clone());
        }
    }

    fn stop_all_live(&mut self, effects: &mut Vec<Effect>) {
        if let RelayCheckState::Running { job_id, stopping } = &mut self.relay
            && !*stopping
        {
            *stopping = true;
            effects.push(Effect::StopJob(*job_id));
        }
        if let Some(job_id) = self.ping_server.job_id()
            && !self.ping_server.is_stopping()
        {
            self.ping_server = DiagServerStatus::Stopping { job_id };
            effects.push(Effect::StopJob(job_id));
        }
        if let PingRunState::Running {
            job_id, stopping, ..
        } = &mut self.ping_run
            && !*stopping
        {
            *stopping = true;
            effects.push(Effect::StopJob(*job_id));
        }
        if let Some(job_id) = self.bench_server.job_id()
            && !self.bench_server.is_stopping()
        {
            self.bench_server = DiagServerStatus::Stopping { job_id };
            effects.push(Effect::StopJob(job_id));
        }
        if let BenchRunState::Running {
            job_id, stopping, ..
        } = &mut self.bench_run
            && !*stopping
        {
            *stopping = true;
            effects.push(Effect::StopJob(*job_id));
        }
    }
}

/// How the user started a chat session before admission completes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatStartMode {
    ServeCode,
    ServePeersOnly,
    ConnectCode,
    ConnectPeer { peer: String },
}

/// State of an outgoing or incoming chat file offer displayed in the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatOfferItem {
    pub id: u64,
    pub outgoing: bool,
    pub name: String,
    pub bytes: u64,
    pub files: usize,
    pub status: ChatOfferStatus,
}

impl ChatOfferItem {
    pub fn is_active(&self) -> bool {
        matches!(
            self.status,
            ChatOfferStatus::Preparing { .. }
                | ChatOfferStatus::Pending
                | ChatOfferStatus::Accepted
                | ChatOfferStatus::Transferring { .. }
        )
    }
}

/// One chronological entry in the in-memory chat transcript (never written to disk).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatTimelineItem {
    Message {
        seq: u64,
        text: String,
        incoming: bool,
        acked: bool,
    },
    Offer(ChatOfferItem),
    System(String),
}

/// Lifecycle of the Chat tab's session.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ChatSessionState {
    #[default]
    Idle,
    Starting {
        job_id: JobId,
        mode: ChatStartMode,
        step: Step,
        code: Option<Code>,
        code_expires_clock: Option<f64>,
        code_not_visible: bool,
        info_note: Option<String>,
        stopping: bool,
    },
    Active {
        job_id: JobId,
        admission: ChatAdmission,
        reconnecting: bool,
        items: Vec<ChatTimelineItem>,
        notice: Option<String>,
        stopping: bool,
    },
    Ended {
        admission: Option<ChatAdmission>,
        items: Vec<ChatTimelineItem>,
        reason: String,
        undelivered: usize,
    },
    Error {
        notice: ErrorNotice,
        details_expanded: bool,
        info_note: Option<String>,
    },
}

/// State of the Chat tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatState {
    pub joining: bool,
    leaving: bool,
    pub selected_peer: Option<String>,
    pub code_error: Option<String>,
    pub session: ChatSessionState,
    /// Arrivals, messages and offers that came while another tab was shown.
    pub unread: usize,
    /// How the last session was started, for "Try again" after a failure.
    pub last_start: Option<ChatStartMode>,
    /// Code typed to join, given back to the field when nobody answers it.
    pub typed_code: Option<Code>,
}

impl ChatState {
    fn sync_selected_peer(&mut self, peers: &[Peer]) {
        let keep = self
            .selected_peer
            .as_ref()
            .is_some_and(|sel| peers.iter().any(|p| p.name == *sel));
        if !keep {
            self.selected_peer = peers.first().map(|p| p.name.clone());
        }
        if let Some(ChatStartMode::ConnectPeer { peer }) = &self.last_start
            && !peers.iter().any(|p| p.name == *peer)
        {
            self.last_start = None;
        }
    }

    pub fn job_id(&self) -> Option<JobId> {
        match &self.session {
            ChatSessionState::Starting { job_id, .. } | ChatSessionState::Active { job_id, .. } => {
                Some(*job_id)
            }
            ChatSessionState::Idle
            | ChatSessionState::Ended { .. }
            | ChatSessionState::Error { .. } => None,
        }
    }

    pub fn owns_job(&self, id: JobId) -> bool {
        self.job_id() == Some(id)
    }

    /// Whether the last failed start can be repeated as it was. A typed code is
    /// given back to its field instead.
    pub fn can_retry(&self) -> bool {
        matches!(self.session, ChatSessionState::Error { .. })
            && matches!(
                self.last_start,
                Some(
                    ChatStartMode::ServeCode
                        | ChatStartMode::ServePeersOnly
                        | ChatStartMode::ConnectPeer { .. }
                )
            )
    }

    pub fn has_live_job(&self) -> bool {
        self.job_id().is_some()
    }

    pub fn is_active_operation(&self) -> bool {
        matches!(
            self.session,
            ChatSessionState::Starting { .. } | ChatSessionState::Active { .. }
        )
    }

    pub fn has_active_countdown(&self) -> bool {
        matches!(
            self.session,
            ChatSessionState::Starting {
                code: Some(_),
                code_expires_clock: Some(_),
                stopping: false,
                ..
            }
        )
    }

    pub fn remaining_code_secs(&self, now: f64) -> Option<u64> {
        match &self.session {
            ChatSessionState::Starting {
                code: Some(_),
                code_expires_clock: Some(expires),
                ..
            } => Some((*expires - now).max(0.0).ceil() as u64),
            _ => None,
        }
    }

    pub fn has_pending_outgoing_offer(&self) -> bool {
        match &self.session {
            ChatSessionState::Active { items, .. } => items.iter().any(|item| {
                matches!(item, ChatTimelineItem::Offer(offer) if offer.outgoing && offer.is_active())
            }),
            _ => false,
        }
    }

    fn stop_live(&mut self, effects: &mut Vec<Effect>) {
        match &mut self.session {
            ChatSessionState::Starting {
                job_id,
                code,
                code_expires_clock,
                code_not_visible,
                stopping,
                ..
            } => {
                *code = None;
                *code_expires_clock = None;
                *code_not_visible = false;
                if !*stopping {
                    *stopping = true;
                    effects.push(Effect::StopJob(*job_id));
                }
            }
            ChatSessionState::Active {
                job_id, stopping, ..
            } => {
                if !*stopping {
                    *stopping = true;
                    effects.push(Effect::StopJob(*job_id));
                }
            }
            ChatSessionState::Idle
            | ChatSessionState::Ended { .. }
            | ChatSessionState::Error { .. } => {}
        }
    }
}

/// Active non-question modal dialog opened by the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modal {
    DiagReminder {
        test: Diagnostic,
        peer: String,
        short_key: String,
    },
    DiagResults {
        test: Diagnostic,
    },
    DiscardTransfer {
        id: JobId,
    },
    InboxConfirm,
    LeaveChat {
        id: JobId,
    },
    Pair {
        mode: PairMode,
        code_error: Option<String>,
    },
    RenameMachine {
        error: Option<String>,
        saving: bool,
    },
    RenamePeer {
        old_name: String,
        error: Option<String>,
        saving: bool,
    },
    RemovePeer {
        name: String,
        error: Option<String>,
        removing: bool,
    },
    QuitConfirm {
        active: ActiveOperations,
    },
}

/// What is still running when the user asks to quit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveOperations {
    pub transfers: usize,
    pub pairings: usize,
    pub shares: usize,
    pub chat: bool,
}

impl ActiveOperations {
    pub fn total(self) -> usize {
        self.transfers + self.pairings + self.shares + usize::from(self.chat)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairMode {
    Choose,
    TypeCode,
}

/// Purpose of an open native file chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilePurpose {
    SendAny,
    ChatOffer(JobId),
}

/// Purpose of an open native folder chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderPurpose {
    SendFolder,
    ReceiveDestination,
    ChangeFailureDestination(JobId),
    InboxDestination,
    ChangeInboxFolder,
    ChatOffer(JobId),
    ChatAcceptOffer { job_id: JobId, offer_id: u64 },
}

/// Persistent address-takeover warning banner (stays visible until dismissed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeoverWarning {
    pub slot: String,
    pub restored: bool,
}

/// State of the paired-machine inbox (`Receive from my machines`).
/// Always starts `Off` with `folder: None` on each launch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InboxState {
    pub folder: Option<PathBuf>,
    pub status: InboxStatus,
    pub details_expanded: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum InboxStatus {
    #[default]
    Off,
    Starting {
        job_id: JobId,
        folder: PathBuf,
    },
    Waiting {
        job_id: JobId,
        folder: PathBuf,
    },
    Receiving {
        job_id: JobId,
        folder: PathBuf,
        incoming_id: u64,
        peer: String,
        name: String,
    },
    Stopping {
        job_id: JobId,
        folder: PathBuf,
    },
    Error {
        folder: PathBuf,
        notice: ErrorNotice,
    },
}

impl InboxState {
    pub fn job_id(&self) -> Option<JobId> {
        match &self.status {
            InboxStatus::Starting { job_id, .. }
            | InboxStatus::Waiting { job_id, .. }
            | InboxStatus::Receiving { job_id, .. }
            | InboxStatus::Stopping { job_id, .. } => Some(*job_id),
            InboxStatus::Off | InboxStatus::Error { .. } => None,
        }
    }

    pub fn is_switch_on(&self) -> bool {
        matches!(
            self.status,
            InboxStatus::Starting { .. }
                | InboxStatus::Waiting { .. }
                | InboxStatus::Receiving { .. }
        )
    }

    pub fn is_live_job(&self) -> bool {
        self.job_id().is_some()
    }

    pub fn is_stopping(&self) -> bool {
        matches!(self.status, InboxStatus::Stopping { .. })
    }
}

/// This machine's confirmation number, still shown after the user typed the other
/// one: the other person may not have heard it yet.
#[derive(Clone, PartialEq, Eq)]
pub struct OwnNumber {
    pub job_id: JobId,
    pub operation: String,
    pub mine: String,
}

/// Interactive security/confirmation question waiting on user input.
/// Dropping any variant automatically cancels its `Reply`.
pub enum PendingQuestion {
    Passphrase {
        generation: Option<u64>,
        job_id: Option<JobId>,
        wrong_before: bool,
        reply: Option<Reply<Secret>>,
    },
    Number {
        job_id: JobId,
        operation: String,
        mine: String,
        attempts_left: usize,
        reply: Option<Reply<String>>,
    },
    Replace {
        job_id: JobId,
        operation: String,
        folder: String,
        replaced: Vec<String>,
        merged: Vec<String>,
        reply: Option<Reply<bool>>,
    },
    PeerName {
        job_id: JobId,
        operation: String,
        issue: PeerNameIssue,
        reason: String,
        validation_error: Option<String>,
        reply: Option<Reply<String>>,
    },
}

impl PendingQuestion {
    fn belongs_to_job(&self, id: JobId) -> bool {
        match self {
            Self::Passphrase { job_id, .. } => *job_id == Some(id),
            Self::Number { job_id, .. }
            | Self::Replace { job_id, .. }
            | Self::PeerName { job_id, .. } => *job_id == id,
        }
    }

    fn cancel(self) {
        match self {
            Self::Passphrase { mut reply, .. } => {
                if let Some(r) = reply.take() {
                    r.cancel();
                }
            }
            Self::Number { mut reply, .. } | Self::PeerName { mut reply, .. } => {
                if let Some(r) = reply.take() {
                    r.cancel();
                }
            }
            Self::Replace { mut reply, .. } => {
                if let Some(r) = reply.take() {
                    r.answer(false);
                }
            }
        }
    }

    fn focus_key(&self) -> Option<&'static str> {
        match self {
            Self::Passphrase { .. } => Some("passphrase-input"),
            Self::Number { .. } => Some("number-input"),
            Self::Replace { .. } => Some("replace-cancel"),
            Self::PeerName { .. } => Some("peer-name-input"),
        }
    }
}

/// Kind of transfer or pairing tracked in the main window's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferKind {
    Pair {
        creating_code: bool,
        /// Code typed by the user, given back to the field when nobody answers it.
        typed_code: Option<Code>,
    },
    SendWithCode {
        path: PathBuf,
        display_name: String,
    },
    SendToPeer {
        path: PathBuf,
        display_name: String,
        peer: String,
    },
    OfferToPeers {
        path: PathBuf,
        display_name: String,
        share: bool,
    },
    ReceiveFromPeer {
        peer: String,
        folder: PathBuf,
    },
    ReceiveWithCode {
        code: Option<Code>,
        folder: PathBuf,
    },
    InboxIncoming {
        inbox_job_id: JobId,
        incoming_id: u64,
        peer: String,
        name: String,
    },
}

fn same_partial(a: &TransferKind, b: &TransferKind) -> bool {
    match (a, b) {
        (
            TransferKind::ReceiveFromPeer {
                peer: a,
                folder: first,
            },
            TransferKind::ReceiveFromPeer {
                peer: b,
                folder: second,
            },
        ) if a == b => {
            let first = std::path::absolute(first).unwrap_or_else(|_| first.clone());
            let second = std::path::absolute(second).unwrap_or_else(|_| second.clone());
            first == second
        }
        (TransferKind::ReceiveWithCode { code: Some(_), .. }, _) => a == b,
        _ => false,
    }
}

/// Completion payload for a succeeded operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferOutcome {
    Paired {
        peer_name: String,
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
        name: String,
        folder: PathBuf,
        path: PathBuf,
        files: usize,
        bytes: u64,
        identical: bool,
    },
    Received {
        name: String,
        folder: PathBuf,
        path: PathBuf,
        files: usize,
        bytes: u64,
    },
    InboxReceived {
        peer: String,
        name: String,
        folder: PathBuf,
        path: PathBuf,
        files: usize,
        bytes: u64,
        identical: bool,
    },
}

/// Lifecycle state of one item in the Transfers list.
#[derive(Clone, Debug, PartialEq)]
pub enum TransferStatus {
    Running {
        step: Step,
        code: Option<Code>,
        code_expires_at: Option<f64>,
        code_not_visible: bool,
        done: u64,
        total: u64,
        stopping: bool,
    },
    Done(TransferOutcome),
    Failed {
        notice: ErrorNotice,
        kept_bytes: Option<u64>,
        discarded: bool,
        discarding: bool,
    },
}

/// One row in the Transfers / active operations section.
#[derive(Clone, Debug)]
pub struct TransferEntry {
    pub id: JobId,
    pub kind: TransferKind,
    pub title: String,
    pub status: TransferStatus,
    pub details_expanded: bool,
    pub info_note: Option<String>,
}

impl TransferEntry {
    pub fn is_running(&self) -> bool {
        matches!(self.status, TransferStatus::Running { .. })
    }

    pub fn is_sending(&self) -> bool {
        matches!(
            self.kind,
            TransferKind::SendWithCode { .. }
                | TransferKind::SendToPeer { .. }
                | TransferKind::OfferToPeers { .. }
        )
    }

    pub fn peer_name(&self) -> Option<&str> {
        match &self.kind {
            TransferKind::SendToPeer { peer, .. }
            | TransferKind::ReceiveFromPeer { peer, .. }
            | TransferKind::InboxIncoming { peer, .. } => Some(peer.as_str()),
            _ => None,
        }
    }

    pub fn can_stop_individually(&self) -> bool {
        !matches!(self.kind, TransferKind::InboxIncoming { .. })
    }

    /// Destination of a reception.
    pub fn folder(&self) -> Option<&Path> {
        match &self.kind {
            TransferKind::ReceiveWithCode { folder, .. }
            | TransferKind::ReceiveFromPeer { folder, .. } => Some(folder),
            _ => None,
        }
    }

    pub fn can_resume(&self) -> bool {
        matches!(
            (&self.kind, &self.status),
            (
                TransferKind::ReceiveWithCode { code: Some(_), .. }
                    | TransferKind::ReceiveFromPeer { .. },
                TransferStatus::Failed {
                    kept_bytes: Some(_),
                    discarded: false,
                    discarding: false,
                    ..
                }
            )
        )
    }

    pub fn remaining_code_secs(&self, now: f64) -> Option<u64> {
        match &self.status {
            TransferStatus::Running {
                code: Some(_),
                code_expires_at: Some(expires),
                ..
            } => Some((*expires - now).max(0.0).ceil() as u64),
            _ => None,
        }
    }
}

/// Side effects requested by pure state transitions.
#[derive(Debug)]
pub enum Effect {
    ReloadInitial(u64),
    RefreshPeers,
    StartJob {
        id: JobId,
        request: Request,
    },
    StopJob(JobId),
    SendChat {
        id: JobId,
        command: ChatCommand,
    },
    DiscardPartial {
        id: JobId,
        code: Code,
        folder: PathBuf,
    },
    DiscardFetch {
        id: JobId,
        peer: String,
        folder: PathBuf,
    },
    SaveSettings(GuiSettings),
    RenameMachine(String),
    RenamePeer {
        old: String,
        new: String,
    },
    RemovePeer(String),
    OpenFileDialog {
        purpose: FilePurpose,
    },
    OpenFolderDialog {
        purpose: FolderPurpose,
        directory: Option<PathBuf>,
    },
    CopyText(String),
    CopySecret(Code),
    RevealPath(PathBuf),
    Announce(String),
    Focus(String),
    /// Scrolls the element with this key into view.
    ScrollTo(String),
    ScheduleCountdownTick,
    ScheduleQuitTimeout,
    CloseWindow,
    ClearPassphraseInput,
    ClearCodeInput,
    SetCodeInput(Code),
    ClearReceiveInput,
    SetReceiveInput(Code),
    ClearNumberInput,
    ClearNameInput,
    SetRenameInput(String),
    ClearRenameInput,
    ClearChatCodeInput,
    SetChatCodeInput(Code),
    ClearChatDraft,
}

/// Complete toolkit-independent state of the desktop app.
pub struct AppState {
    pub load: LoadState,
    pub load_generation: u64,
    pub load_in_flight: bool,
    pub is_demo_scene: bool,
    pub machine: Option<Machine>,
    pub peers: Vec<Peer>,
    pub settings: GuiSettings,
    pub tab: MainTab,
    pub files: FilesState,
    pub transfers_open: bool,
    pub chat: ChatState,
    pub diagnostics: DiagnosticsState,
    pub inbox: InboxState,
    pub takeover_warning: Option<TakeoverWarning>,
    pub open_peer_menu: Option<String>,
    pub modal: Option<Modal>,
    pub questions: VecDeque<PendingQuestion>,
    pub own_numbers: Vec<OwnNumber>,
    pub transfers: Vec<TransferEntry>,
    invalidated_peer_jobs: HashSet<JobId>,
    pub next_job_id: JobId,
    pub clock: f64,
    pub last_countdown_tick: Option<u64>,
    pub quitting: bool,
    pub quit_deadline: Option<f64>,
    pub drop_error: Option<String>,
    pub details_expanded: bool,
    pub status_banner: Option<String>,
    /// Snapshot-only theme override (`None` in normal runs so system theme is followed).
    pub theme_override: Option<bool>,
    #[cfg(test)]
    pub last_replace_answer: Option<bool>,
    #[cfg(test)]
    pub last_remove_confirmed: Option<bool>,
    #[cfg(test)]
    pub last_quit_confirmed: Option<bool>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        Self {
            load: LoadState::Loading,
            load_generation: 0,
            load_in_flight: false,
            is_demo_scene: false,
            machine: None,
            peers: Vec::new(),
            settings: GuiSettings::default(),
            tab: MainTab::default(),
            files: FilesState::default(),
            transfers_open: false,
            chat: ChatState::default(),
            diagnostics: DiagnosticsState::default(),
            inbox: InboxState::default(),
            takeover_warning: None,
            open_peer_menu: None,
            modal: None,
            questions: VecDeque::new(),
            own_numbers: Vec::new(),
            transfers: Vec::new(),
            invalidated_peer_jobs: HashSet::new(),
            next_job_id: 1,
            clock: 0.0,
            last_countdown_tick: None,
            quitting: false,
            quit_deadline: None,
            drop_error: None,
            details_expanded: false,
            status_banner: None,
            theme_override: None,
            #[cfg(test)]
            last_replace_answer: None,
            #[cfg(test)]
            last_remove_confirmed: None,
            #[cfg(test)]
            last_quit_confirmed: None,
        }
    }

    /// Demo state for headless `--snap` and windowed `--scene` previews.
    pub fn demo_main(dark: bool) -> Self {
        Self {
            load: LoadState::Ready,
            load_generation: 0,
            load_in_flight: false,
            is_demo_scene: true,
            machine: Some(Machine {
                name: "laptop".into(),
                short_key: "4f2a9c18".into(),
                protected: true,
                relay: RelayInfo::Public,
            }),
            peers: vec![
                Peer {
                    name: "nas".into(),
                    short_key: "91b03e7d".into(),
                    announced: "nas".into(),
                    paired_date: "2026-12-03".into(),
                },
                Peer {
                    name: "desktop".into(),
                    short_key: "c6e12a44".into(),
                    announced: "desktop".into(),
                    paired_date: "2026-11-20".into(),
                },
            ],
            settings: GuiSettings::default(),
            tab: MainTab::default(),
            files: FilesState::default(),
            transfers_open: false,
            chat: ChatState {
                selected_peer: Some("nas".into()),
                ..ChatState::default()
            },
            diagnostics: DiagnosticsState {
                selected_peer: Some("nas".into()),
                ..DiagnosticsState::default()
            },
            inbox: InboxState::default(),
            takeover_warning: None,
            open_peer_menu: None,
            modal: None,
            questions: VecDeque::new(),
            own_numbers: Vec::new(),
            transfers: Vec::new(),
            invalidated_peer_jobs: HashSet::new(),
            next_job_id: 1,
            clock: 0.0,
            last_countdown_tick: None,
            quitting: false,
            quit_deadline: None,
            drop_error: None,
            details_expanded: false,
            status_banner: None,
            theme_override: Some(dark),
            #[cfg(test)]
            last_replace_answer: None,
            #[cfg(test)]
            last_remove_confirmed: None,
            #[cfg(test)]
            last_quit_confirmed: None,
        }
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing an unpaired machine.
    pub fn demo_empty(dark: bool) -> Self {
        Self {
            peers: Vec::new(),
            ..Self::demo_main(dark)
        }
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the passphrase modal.
    pub fn demo_passphrase(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.questions.push_back(PendingQuestion::Passphrase {
            generation: None,
            job_id: None,
            wrong_before: true,
            reply: None,
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing an active send-with-code card and a completed reception.
    pub fn demo_send_code(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.transfers_open = true;
        let code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
        state.transfers.push(TransferEntry {
            id: 1,
            kind: TransferKind::SendWithCode {
                path: PathBuf::from("/tmp/photos"),
                display_name: "photos".into(),
            },
            title: text::sending_title("photos"),
            status: TransferStatus::Running {
                step: Step::WaitingForPeer,
                code: Some(code),
                code_expires_at: Some(265.0),
                code_not_visible: false,
                done: 0,
                total: 0,
                stopping: false,
            },
            details_expanded: false,
            info_note: None,
        });
        state.transfers.push(TransferEntry {
            id: 2,
            kind: TransferKind::ReceiveWithCode {
                code: None,
                folder: PathBuf::from("/tmp/Downloads"),
            },
            title: "report.pdf".into(),
            status: TransferStatus::Done(TransferOutcome::Received {
                name: "report.pdf".into(),
                folder: PathBuf::from("/tmp/Downloads"),
                path: PathBuf::from("/tmp/Downloads/report.pdf"),
                files: 1,
                bytes: 2 * 1024 * 1024,
            }),
            details_expanded: false,
            info_note: None,
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the 6-digit number confirmation dialog.
    pub fn demo_number(dark: bool) -> Self {
        let mut state = Self::demo_send_code(dark);
        state.questions.push_back(PendingQuestion::Number {
            job_id: 1,
            operation: text::sending_title("photos"),
            mine: "418 052".into(),
            attempts_left: 2,
            reply: None,
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the replacement confirmation dialog.
    pub fn demo_replace(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.questions.push_back(PendingQuestion::Replace {
            job_id: 1,
            operation: text::RECEIVING_WITH_CODE_TITLE.into(),
            folder: "/home/user/Downloads".into(),
            replaced: vec!["report.pdf".into(), "notes/draft.md".into()],
            merged: vec!["photos".into()],
            reply: None,
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the Receive with a code modal.
    pub fn demo_receive_code(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.select_tab(MainTab::Files);
        state.files.mode = FileMode::Receive;
        state.files.folder = Some(PathBuf::from("/home/user/Downloads"));
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing an active paired-machine inbox and send-to-peer transfer.
    pub fn demo_inbox(dark: bool) -> Self {
        let mut state = Self::demo_receive_code(dark);
        let folder = PathBuf::from("/home/user/Downloads");
        state.inbox.folder = Some(folder.clone());
        state.inbox.status = InboxStatus::Waiting {
            job_id: 10,
            folder: folder.clone(),
        };
        state.transfers.push(TransferEntry {
            id: 1,
            kind: TransferKind::SendToPeer {
                path: PathBuf::from("/home/user/photos"),
                display_name: "photos".into(),
                peer: "nas".into(),
            },
            title: text::send_to_peer_title("photos", "nas"),
            status: TransferStatus::Running {
                step: Step::Transferring,
                code: None,
                code_expires_at: None,
                code_not_visible: false,
                done: 6_400_000,
                total: 10_485_760,
                stopping: false,
            },
            details_expanded: false,
            info_note: None,
        });
        state.transfers.push(TransferEntry {
            id: 2,
            kind: TransferKind::InboxIncoming {
                inbox_job_id: 10,
                incoming_id: 1,
                peer: "desktop".into(),
                name: "notes.pdf".into(),
            },
            title: text::incoming_title("notes.pdf", "desktop"),
            status: TransferStatus::Done(TransferOutcome::InboxReceived {
                peer: "desktop".into(),
                name: "notes.pdf".into(),
                folder: folder.clone(),
                path: folder.join("notes.pdf"),
                files: 1,
                bytes: 1_572_864,
                identical: false,
            }),
            details_expanded: false,
            info_note: None,
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing a persistent address-takeover warning banner.
    pub fn demo_takeover(dark: bool) -> Self {
        let mut state = Self::demo_inbox(dark);
        state.takeover_warning = Some(TakeoverWarning {
            slot: "default".into(),
            restored: false,
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the peer removal confirmation dialog.
    pub fn demo_remove_peer(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.modal = Some(Modal::RemovePeer {
            name: "nas".into(),
            error: None,
            removing: false,
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the quit confirmation dialog with 2 active transfers.
    pub fn demo_quit(dark: bool) -> Self {
        let mut state = Self::demo_inbox(dark);
        state.modal = Some(Modal::QuitConfirm {
            active: ActiveOperations {
                transfers: 2,
                ..ActiveOperations::default()
            },
        });
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the Chat tab with an active paired-machine session, messages, and file offers.
    pub fn demo_chat(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.tab = MainTab::Chat;
        state.chat.session = ChatSessionState::Active {
            job_id: 30,
            admission: ChatAdmission::PairedMachine { peer: "nas".into() },
            reconnecting: false,
            items: vec![
                ChatTimelineItem::Message {
                    seq: 1,
                    text: "Hey! Ready for the release bundle?".into(),
                    incoming: true,
                    acked: true,
                },
                ChatTimelineItem::Message {
                    seq: 1,
                    text: "Yes — uploading the signed notes now.\nLet me know once verified."
                        .into(),
                    incoming: false,
                    acked: true,
                },
                ChatTimelineItem::Offer(ChatOfferItem {
                    id: 1,
                    outgoing: false,
                    name: "release-notes.pdf".into(),
                    bytes: 2 * 1024 * 1024,
                    files: 1,
                    status: ChatOfferStatus::Completed {
                        path: Some(PathBuf::from("/home/demo/Downloads/release-notes.pdf")),
                        files: 1,
                        bytes: 2 * 1024 * 1024,
                    },
                }),
                ChatTimelineItem::Offer(ChatOfferItem {
                    id: 2,
                    outgoing: false,
                    name: "screenshots".into(),
                    bytes: 8 * 1024 * 1024,
                    files: 6,
                    status: ChatOfferStatus::Pending,
                }),
            ],
            notice: None,
            stopping: false,
        };
        state
    }

    /// The other number was typed: this machine's own number stays in view.
    #[cfg(any(test, debug_assertions))]
    pub fn demo_own_number(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.start_pair_job(None);
        state.own_numbers.push(OwnNumber {
            job_id: state.transfers[0].id,
            operation: text::PAIRING_TITLE.to_owned(),
            mine: "123 456".to_owned(),
        });
        state.chat.unread = 2;
        state
    }

    /// A reception that stopped with data to resume.
    #[cfg(any(test, debug_assertions))]
    pub fn demo_resume(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.start_receive_from_peer("nas".to_owned(), PathBuf::from("/home/user/Downloads"));
        let id = state.transfers[0].id;
        state.on_job_event(
            id,
            Event::Finished(Err(Failure {
                kind: FailureKind::Lost {
                    kept: Some(6_400_000),
                },
                details: "connection lost".to_owned(),
            })),
            0.0,
        );
        state
    }

    /// Choosing how to send an item while another one is already shared.
    #[cfg(any(test, debug_assertions))]
    pub fn demo_send_picker(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.open_send_picker(PathBuf::from("/home/user/photos"));
        state.confirm_offer_to_peers(true);
        state.open_send_picker(PathBuf::from("/home/user/report.pdf"));
        state
    }

    #[cfg(any(test, debug_assertions))]
    /// Demo state showing the Diagnostics & Benchmarks tab with live/completed results.
    pub fn demo_diagnostics(dark: bool) -> Self {
        let mut state = Self::demo_main(dark);
        state.tab = MainTab::Diagnostics;
        state.diagnostics.relay = RelayCheckState::Done(RelayCheckResult {
            relay: "https://euw1-1.relay.n0.iroh-canary.iroh.link/".into(),
            custom: false,
            registration_ms: 28.4,
        });
        state.diagnostics.ping_server = DiagServerStatus::Waiting { job_id: 20 };
        state.diagnostics.ping_run = PingRunState::Done {
            peer: "nas".into(),
            samples: vec![
                PingSample {
                    seq: 1,
                    rtt_ms: 14.2,
                    route: "direct".into(),
                    carrier: "UDP".into(),
                },
                PingSample {
                    seq: 2,
                    rtt_ms: 12.8,
                    route: "direct".into(),
                    carrier: "UDP".into(),
                },
                PingSample {
                    seq: 3,
                    rtt_ms: 13.5,
                    route: "direct".into(),
                    carrier: "UDP".into(),
                },
            ],
        };
        state.diagnostics.bench_run = BenchRunState::Done {
            peer: "nas".into(),
            results: vec![
                BenchResult {
                    direction: BenchDirection::Upload,
                    bytes: 16 * 1024 * 1024,
                    seconds: 0.84,
                    mbps: 159.8,
                    route: "direct".into(),
                    carrier: "UDP".into(),
                },
                BenchResult {
                    direction: BenchDirection::Download,
                    bytes: 16 * 1024 * 1024,
                    seconds: 0.72,
                    mbps: 186.4,
                    route: "direct".into(),
                    carrier: "UDP".into(),
                },
            ],
        };
        state
    }

    /// Return from Transfers to a top-level section.
    pub fn select_tab(&mut self, tab: MainTab) {
        self.open_peer_menu = None;
        self.tab = tab;
        self.transfers_open = false;
        if tab == MainTab::Chat {
            self.chat.unread = 0;
        }
    }

    fn chat_visible(&self) -> bool {
        self.tab == MainTab::Chat && !self.transfers_open
    }

    pub fn toggle_transfers(&mut self) {
        if self.transfers_open {
            self.select_tab(self.tab);
        } else {
            self.open_peer_menu = None;
            self.transfers_open = true;
        }
    }

    /// Shows the row of a transfer the user has just started, whatever tab they were on.
    fn show_transfer(&mut self, id: JobId) -> Effect {
        self.open_peer_menu = None;
        self.transfers_open = true;
        Effect::ScrollTo(format!("transfer-{id}"))
    }

    /// Shows a short message in the banner pinned at the top of the window.
    fn show_status(&mut self, message: &str) -> Vec<Effect> {
        self.status_banner = Some(message.to_owned());
        vec![Effect::Announce(message.to_owned())]
    }

    /// Returns the front pending interactive question, if any.
    pub fn active_question(&self) -> Option<&PendingQuestion> {
        self.questions.front()
    }

    /// Number of active user-facing operations that require confirmation before quitting.
    /// An idle inbox or diagnostic server/probe does NOT count as a running transfer.
    pub fn active_operations(&self) -> ActiveOperations {
        let mut active = ActiveOperations {
            chat: self.chat.is_active_operation(),
            ..ActiveOperations::default()
        };
        for entry in self.transfers.iter().filter(|t| t.is_running()) {
            match entry.kind {
                TransferKind::Pair { .. } => active.pairings += 1,
                TransferKind::OfferToPeers { .. } => active.shares += 1,
                _ => active.transfers += 1,
            }
        }
        active
    }

    #[cfg(test)]
    pub fn active_operation_count(&self) -> usize {
        self.active_operations().total()
    }

    /// Whether an item is being offered to the paired machines. The relay address used
    /// for offers belongs to one job, so only one item can be shared at a time.
    pub fn has_active_offer(&self) -> bool {
        self.transfers
            .iter()
            .any(|t| t.is_running() && matches!(t.kind, TransferKind::OfferToPeers { .. }))
    }

    /// Whether any backend core `Job` (including idle inbox/diagnostic jobs) is still alive and must close cleanly.
    pub fn has_any_live_job(&self) -> bool {
        self.inbox.is_live_job()
            || self.chat.has_live_job()
            || self.diagnostics.has_any_live_job()
            || self
                .transfers
                .iter()
                .any(|t| t.is_running() && !matches!(t.kind, TransferKind::InboxIncoming { .. }))
    }

    /// Whether a pairing operation is currently running (at most one pairing at a time).
    pub fn has_active_pairing(&self) -> bool {
        self.transfers
            .iter()
            .any(|t| t.is_running() && matches!(t.kind, TransferKind::Pair { .. }))
    }

    /// Whether any running transfer or chat is displaying a live code countdown.
    pub fn has_active_countdown(&self) -> bool {
        self.chat.has_active_countdown()
            || self.transfers.iter().any(|t| {
                matches!(
                    t.status,
                    TransferStatus::Running {
                        code: Some(_),
                        code_expires_at: Some(_),
                        stopping: false,
                        ..
                    }
                )
            })
    }

    /// Updates logical clock from `poll`; returns `(view_changed, effects)`.
    /// Handles both 1-second code countdown refreshes and the 5-second quit deadline.
    pub fn on_clock_tick(&mut self, clock: f64) -> (bool, Vec<Effect>) {
        self.clock = clock;
        if self.quitting && self.quit_deadline.is_some_and(|deadline| clock >= deadline) {
            self.quit_deadline = None;
            return (false, vec![Effect::CloseWindow]);
        }
        if !self.has_active_countdown() {
            self.last_countdown_tick = None;
            return (false, Vec::new());
        }
        let whole = clock.max(0.0).floor() as u64;
        if self.last_countdown_tick != Some(whole) {
            self.last_countdown_tick = Some(whole);
            (true, Vec::new())
        } else {
            (false, Vec::new())
        }
    }

    /// Claims the initial startup load when not in a demo scene and no load is already in flight.
    pub fn begin_initial_load(&mut self) -> Option<u64> {
        if self.is_demo_scene || self.load_in_flight || self.load != LoadState::Loading {
            return None;
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        self.load_in_flight = true;
        Some(self.load_generation)
    }

    /// Stores freshly loaded machine identity, peer list, and GUI settings.
    pub fn on_loaded(
        &mut self,
        generation: u64,
        machine: Machine,
        peers: Vec<Peer>,
        settings: GuiSettings,
    ) -> Vec<Effect> {
        if generation != self.load_generation {
            return Vec::new();
        }
        let had_prompt = self.clear_startup_passphrase_prompts();
        self.machine = Some(sanitize_machine(machine));
        self.peers = peers.into_iter().map(sanitize_peer).collect();
        self.chat.sync_selected_peer(&self.peers);
        self.diagnostics.sync_selected_peer(&self.peers);
        self.files.target = self
            .files
            .target
            .take()
            .filter(|name| self.peers.iter().any(|p| p.name == *name));
        self.files.source = self
            .files
            .source
            .take()
            .filter(|name| self.peers.iter().any(|p| p.name == *name));
        self.settings = settings.sanitized();
        self.load = LoadState::Ready;
        self.load_in_flight = false;
        self.details_expanded = false;
        self.status_banner = None;
        if had_prompt {
            vec![Effect::ClearPassphraseInput]
        } else {
            Vec::new()
        }
    }

    /// Refreshes the paired-machine list (e.g. after pairing, rename, or remove).
    pub fn on_peers_refreshed(&mut self, peers: Vec<Peer>) {
        let peers: Vec<_> = peers.into_iter().map(sanitize_peer).collect();
        let changed: Vec<_> = self
            .peers
            .iter()
            .filter(|old| {
                !peers
                    .iter()
                    .any(|new| new.name == old.name && new.short_key == old.short_key)
            })
            .map(|p| p.name.clone())
            .collect();
        for alias in changed {
            self.invalidate_peer_alias(&alias);
            for selection in [&mut self.files.target, &mut self.files.source] {
                if selection.as_deref() == Some(alias.as_str()) {
                    *selection = None;
                }
            }
            if matches!(&self.chat.last_start, Some(ChatStartMode::ConnectPeer { peer }) if *peer == alias)
            {
                self.chat.last_start = None;
            }
        }
        self.peers = peers;
        self.chat.sync_selected_peer(&self.peers);
        self.diagnostics.sync_selected_peer(&self.peers);
        self.files.target = self
            .files
            .target
            .take()
            .filter(|name| self.peers.iter().any(|p| p.name == *name));
        self.files.source = self
            .files
            .source
            .take()
            .filter(|name| self.peers.iter().any(|p| p.name == *name));
        if let Some(open) = &self.open_peer_menu
            && !self.peers.iter().any(|p| p.name == *open)
        {
            self.open_peer_menu = None;
        }
    }

    /// Records a startup loading failure for the current generation and clears startup prompts.
    pub fn on_load_failed(&mut self, generation: u64, failure: Failure) -> Vec<Effect> {
        if generation != self.load_generation {
            return Vec::new();
        }
        self.clear_startup_passphrase_prompts();
        let mut notice = describe_failure(&failure);
        // Only cancelling the passphrase stops the startup.
        if matches!(failure.kind, FailureKind::Stopped { .. }) {
            notice.message = text::ERR_KEY_LOCKED.to_owned();
            notice.action = Some(ErrorAction::TryAgain);
            notice.details.clear();
        }
        let announcement = notice.message.clone();
        self.load = LoadState::Failed(notice);
        self.load_in_flight = false;
        self.details_expanded = false;
        self.status_banner = None;
        vec![Effect::ClearPassphraseInput, Effect::Announce(announcement)]
    }

    /// Opens (or replaces) the startup passphrase modal requested by core.
    pub fn on_passphrase_prompt(
        &mut self,
        generation: u64,
        prompt: PassphrasePrompt,
    ) -> Vec<Effect> {
        if generation != self.load_generation || !self.load_in_flight {
            prompt.reply.cancel();
            return Vec::new();
        }
        self.clear_startup_passphrase_prompts();
        let announcement = if prompt.wrong_before {
            text::PASSPHRASE_WRONG.to_owned()
        } else {
            text::PASSPHRASE_PROMPT_ANNOUNCEMENT.to_owned()
        };
        self.questions.push_front(PendingQuestion::Passphrase {
            generation: Some(generation),
            job_id: None,
            wrong_before: prompt.wrong_before,
            reply: Some(prompt.reply),
        });
        vec![
            Effect::ClearPassphraseInput,
            Effect::Focus("passphrase-input".into()),
            Effect::Announce(announcement),
        ]
    }

    /// Answers an open passphrase prompt with `secret`.
    pub fn submit_passphrase(&mut self, secret: Secret) -> Vec<Effect> {
        if !matches!(
            self.questions.front(),
            Some(PendingQuestion::Passphrase { .. })
        ) {
            return vec![Effect::ClearPassphraseInput];
        }
        if let Some(PendingQuestion::Passphrase { mut reply, .. }) = self.questions.pop_front()
            && let Some(r) = reply.take()
        {
            r.answer(secret);
        }
        let mut effects = vec![Effect::ClearPassphraseInput];
        self.push_next_question_focus(&mut effects);
        effects
    }

    /// Cancels an open passphrase prompt.
    pub fn cancel_passphrase(&mut self) -> Vec<Effect> {
        if !matches!(
            self.questions.front(),
            Some(PendingQuestion::Passphrase { .. })
        ) {
            return vec![Effect::ClearPassphraseInput];
        }
        if let Some(question) = self.questions.pop_front() {
            question.cancel();
        }
        let mut effects = vec![
            Effect::ClearPassphraseInput,
            Effect::Announce(text::PASSPHRASE_CANCELLED_ANNOUNCEMENT.to_owned()),
        ];
        self.push_next_question_focus(&mut effects);
        effects
    }

    /// Retries initial loading after a startup failure, ignoring duplicate triggers while loading.
    pub fn retry_load(&mut self) -> Vec<Effect> {
        if self.load == LoadState::Loading || self.load_in_flight {
            return Vec::new();
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        self.load = LoadState::Loading;
        self.load_in_flight = true;
        self.details_expanded = false;
        self.status_banner = None;
        vec![Effect::ReloadInitial(self.load_generation)]
    }

    pub fn toggle_details(&mut self) {
        self.details_expanded = !self.details_expanded;
    }

    pub fn copy_error_details(&mut self) -> Vec<Effect> {
        let LoadState::Failed(notice) = &self.load else {
            return Vec::new();
        };
        let details = notice.details.clone();
        self.status_banner = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    pub fn dismiss_status_banner(&mut self) {
        self.status_banner = None;
    }

    /// Handles file/folder drop on the main screen's drop zone.
    pub fn on_paths_dropped(&mut self, paths: &[PathBuf]) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || paths.is_empty() {
            return Vec::new();
        }
        if paths.len() > 1 {
            self.drop_error = Some(text::DROP_MULTIPLE_REFUSED.to_owned());
            return vec![Effect::Announce(text::DROP_MULTIPLE_REFUSED.to_owned())];
        }
        self.open_send_picker(paths[0].clone())
    }

    /// The same selection can be sent directly or shared for download.
    pub fn open_send_picker(&mut self, path: PathBuf) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        let mut effects = self.select_file_mode(if self.files.mode == FileMode::Share {
            FileMode::Share
        } else {
            FileMode::Send
        });
        self.files.item = Some(path);
        effects.push(Effect::Focus("send-confirm".into()));
        effects
    }

    pub fn select_file_mode(&mut self, mode: FileMode) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        self.select_tab(MainTab::Files);
        self.drop_error = None;
        self.files.code_error = None;
        self.files.folder_error = None;
        if matches!(mode, FileMode::Receive | FileMode::Fetch) && self.files.folder.is_none() {
            self.files.folder = settings::initial_destination(&self.settings);
        }
        let clear = self.files.mode == FileMode::Receive && mode != FileMode::Receive;
        self.files.mode = mode;
        if clear {
            vec![Effect::ClearReceiveInput]
        } else {
            Vec::new()
        }
    }

    pub fn open_send_to_peer_choice(&mut self, peer: String) -> Vec<Effect> {
        if self.load != LoadState::Ready
            || self.quitting
            || !self.peers.iter().any(|p| p.name == peer)
        {
            return Vec::new();
        }
        self.files.target = Some(peer);
        self.select_file_mode(FileMode::Send)
    }

    /// Requests opening a native file dialog to pick a file to send.
    pub fn request_choose_file(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        self.drop_error = None;
        vec![Effect::OpenFileDialog {
            purpose: FilePurpose::SendAny,
        }]
    }

    /// Requests opening a native folder dialog to pick a folder to send.
    pub fn request_choose_folder(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        self.drop_error = None;
        vec![Effect::OpenFolderDialog {
            purpose: FolderPurpose::SendFolder,
            directory: None,
        }]
    }

    /// Handles the result of a native file dialog.
    pub fn on_file_chosen(&mut self, purpose: FilePurpose, path: PathBuf) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        match purpose {
            FilePurpose::SendAny => self.open_send_picker(path),
            FilePurpose::ChatOffer(job_id) => {
                if self.chat.owns_job(job_id) {
                    self.send_chat_offer(path)
                } else {
                    Vec::new()
                }
            }
        }
    }

    pub fn confirm_send_with_code(&mut self) -> Vec<Effect> {
        let Some(path) = self.files.item.take() else {
            return Vec::new();
        };
        let display_name = safe_path_name(&path);
        self.start_send_with_code(path, display_name)
    }

    pub fn confirm_send_to_peer(&mut self, peer: String) -> Vec<Effect> {
        if !self.peers.iter().any(|p| p.name == peer) {
            return Vec::new();
        }
        let Some(path) = self.files.item.take() else {
            return Vec::new();
        };
        let display_name = safe_path_name(&path);
        self.start_send_to_peer(path, display_name, peer)
    }

    pub fn confirm_offer_to_peers(&mut self, share: bool) -> Vec<Effect> {
        if self.has_active_offer() {
            return self.show_status(text::SEND_OFFER_BUSY);
        }
        if self.peers.is_empty() {
            return Vec::new();
        }
        let Some(path) = self.files.item.take() else {
            return Vec::new();
        };
        let display_name = safe_path_name(&path);
        self.start_offer_to_peers(path, display_name, share)
    }

    pub fn open_fetch(&mut self, peer: Option<String>) -> Vec<Effect> {
        self.files.source = peer.or_else(|| self.peers.first().map(|p| p.name.clone()));
        self.select_file_mode(FileMode::Fetch)
    }

    pub fn confirm_fetch(&mut self) -> Vec<Effect> {
        let (Some(peer), Some(folder)) = (self.files.source.clone(), self.files.folder.clone())
        else {
            return Vec::new();
        };
        if self.quitting || !self.peers.iter().any(|p| p.name == peer) {
            return Vec::new();
        }
        let mut effects = self.remember_destination(folder.clone());
        effects.extend(self.start_receive_from_peer(peer, folder));
        effects
    }

    fn start_offer_to_peers(
        &mut self,
        path: PathBuf,
        display_name: String,
        share: bool,
    ) -> Vec<Effect> {
        if self.quitting || self.peers.is_empty() {
            return Vec::new();
        }
        if self.has_active_offer() {
            return self.show_status(text::SEND_OFFER_BUSY);
        }
        let id = self.alloc_job_id();
        let title = text::offering_title(&display_name, share);
        self.transfers.insert(
            0,
            TransferEntry {
                id,
                kind: TransferKind::OfferToPeers {
                    path: path.clone(),
                    display_name,
                    share,
                },
                title,
                status: TransferStatus::Running {
                    step: Step::Preparing,
                    code: None,
                    code_expires_at: None,
                    code_not_visible: false,
                    done: 0,
                    total: 0,
                    stopping: false,
                },
                details_expanded: false,
                info_note: None,
            },
        );
        vec![
            self.show_transfer(id),
            Effect::StartJob {
                id,
                request: Request::OfferToPeers { path, share },
            },
        ]
    }

    fn start_receive_from_peer(&mut self, peer: String, folder: PathBuf) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        let kind = TransferKind::ReceiveFromPeer {
            peer: peer.clone(),
            folder: folder.clone(),
        };
        if self.transfers.iter().any(|entry| {
            same_partial(&entry.kind, &kind)
                && matches!(
                    entry.status,
                    TransferStatus::Failed {
                        discarding: true,
                        ..
                    }
                )
        }) {
            return self.show_status(text::DISCARD_BUSY);
        }
        let safe_peer = app::safe_text(&peer);
        let id = self.alloc_job_id();
        self.transfers.insert(
            0,
            TransferEntry {
                id,
                kind,
                title: text::fetching_from_peer_title(&safe_peer),
                status: TransferStatus::Running {
                    step: Step::Registering,
                    code: None,
                    code_expires_at: None,
                    code_not_visible: false,
                    done: 0,
                    total: 0,
                    stopping: false,
                },
                details_expanded: false,
                info_note: None,
            },
        );
        vec![
            self.show_transfer(id),
            Effect::StartJob {
                id,
                request: Request::ReceiveFromPeer { peer, folder },
            },
        ]
    }

    fn start_send_with_code(&mut self, path: PathBuf, display_name: String) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        let id = self.alloc_job_id();
        let title = text::sending_title(&display_name);
        self.transfers.insert(
            0,
            TransferEntry {
                id,
                kind: TransferKind::SendWithCode {
                    path: path.clone(),
                    display_name,
                },
                title,
                status: TransferStatus::Running {
                    step: Step::Preparing,
                    code: None,
                    code_expires_at: None,
                    code_not_visible: false,
                    done: 0,
                    total: 0,
                    stopping: false,
                },
                details_expanded: false,
                info_note: None,
            },
        );
        vec![
            self.show_transfer(id),
            Effect::StartJob {
                id,
                request: Request::SendWithCode { path },
            },
        ]
    }

    fn start_send_to_peer(
        &mut self,
        path: PathBuf,
        display_name: String,
        peer: String,
    ) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        let safe_peer = app::safe_text(&peer);
        let id = self.alloc_job_id();
        let title = text::send_to_peer_title(&display_name, &safe_peer);
        self.transfers.insert(
            0,
            TransferEntry {
                id,
                kind: TransferKind::SendToPeer {
                    path: path.clone(),
                    display_name,
                    peer: peer.clone(),
                },
                title,
                status: TransferStatus::Running {
                    step: Step::Preparing,
                    code: None,
                    code_expires_at: None,
                    code_not_visible: false,
                    done: 0,
                    total: 0,
                    stopping: false,
                },
                details_expanded: false,
                info_note: None,
            },
        );
        vec![
            self.show_transfer(id),
            Effect::StartJob {
                id,
                request: Request::SendToPeer { path, peer },
            },
        ]
    }

    fn open_receive_code(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        self.select_file_mode(FileMode::Receive);
        vec![
            Effect::ClearReceiveInput,
            Effect::Focus("receive-code-input".into()),
        ]
    }

    pub fn request_change_receive_folder(&self) -> Vec<Effect> {
        vec![Effect::OpenFolderDialog {
            purpose: FolderPurpose::ReceiveDestination,
            directory: self.files.folder.clone(),
        }]
    }

    /// Handles the result of a native folder dialog.
    pub fn on_folder_chosen(&mut self, purpose: FolderPurpose, folder: PathBuf) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        match purpose {
            FolderPurpose::SendFolder => self.open_send_picker(folder),
            FolderPurpose::ReceiveDestination => {
                self.files.folder = Some(folder.clone());
                self.files.folder_error = None;
                self.remember_destination(folder)
            }
            FolderPurpose::ChangeFailureDestination(id) => {
                if self.retry_target_unavailable(id) {
                    return self.show_status(text::TRANSFER_PEER_CHANGED);
                }
                enum ChangeDest {
                    Code(Code),
                    Peer(String),
                }
                let mut effects = self.remember_destination(folder.clone());
                let target =
                    self.transfers.iter_mut().find(|t| t.id == id).and_then(
                        |entry| match &mut entry.kind {
                            TransferKind::ReceiveWithCode { code, folder: dst } => {
                                *dst = folder.clone();
                                code.clone().map(ChangeDest::Code)
                            }
                            TransferKind::ReceiveFromPeer { peer, folder: dst } => {
                                *dst = folder.clone();
                                Some(ChangeDest::Peer(peer.clone()))
                            }
                            _ => None,
                        },
                    );
                match target {
                    Some(ChangeDest::Code(code)) => {
                        effects.extend(self.restart_receive_with_code(id, code, folder));
                    }
                    Some(ChangeDest::Peer(peer)) => {
                        self.dismiss_transfer(id);
                        effects.extend(self.start_receive_from_peer(peer, folder));
                    }
                    None => {}
                }
                effects
            }
            FolderPurpose::InboxDestination => {
                self.inbox.folder = Some(folder.clone());
                let mut effects = self.remember_destination(folder.clone());
                effects.extend(self.start_inbox(folder));
                effects
            }
            FolderPurpose::ChangeInboxFolder => {
                self.inbox.folder = Some(folder.clone());
                let mut effects = self.remember_destination(folder.clone());
                if matches!(self.inbox.status, InboxStatus::Error { .. }) {
                    effects.extend(self.start_inbox(folder));
                }
                effects
            }
            FolderPurpose::ChatOffer(job_id) => {
                if self.chat.owns_job(job_id) {
                    self.send_chat_offer(folder)
                } else {
                    Vec::new()
                }
            }
            FolderPurpose::ChatAcceptOffer { job_id, offer_id } => {
                if !self.chat.owns_job(job_id) {
                    return Vec::new();
                }
                let mut effects = self.remember_destination(folder.clone());
                effects.extend(self.accept_chat_offer(offer_id, folder));
                effects
            }
        }
    }

    /// Toggles the paired-machine inbox (`Receive from my machines`).
    /// Always starts off at launch; asks for a folder the first time in a session.
    pub fn toggle_inbox(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        match self.inbox.status.clone() {
            InboxStatus::Off | InboxStatus::Error { .. } => {
                if self.peers.is_empty() {
                    return Vec::new();
                }
                if let Some(folder) = self.inbox.folder.clone() {
                    self.start_inbox(folder)
                } else {
                    vec![Effect::OpenFolderDialog {
                        purpose: FolderPurpose::InboxDestination,
                        directory: settings::initial_destination(&self.settings),
                    }]
                }
            }
            InboxStatus::Starting { job_id, folder }
            | InboxStatus::Waiting { job_id, folder }
            | InboxStatus::Receiving { job_id, folder, .. } => {
                self.inbox.status = InboxStatus::Stopping { job_id, folder };
                let mut effects = vec![Effect::StopJob(job_id)];
                self.cancel_questions_for_job(job_id, &mut effects);
                effects
            }
            InboxStatus::Stopping { .. } => Vec::new(),
        }
    }

    pub fn request_inbox_toggle(&mut self) -> Vec<Effect> {
        if self.inbox.is_switch_on() {
            return self.toggle_inbox();
        }
        if self.load == LoadState::Ready
            && !self.quitting
            && self.modal.is_none()
            && !self.peers.is_empty()
        {
            self.modal = Some(Modal::InboxConfirm);
        }
        Vec::new()
    }

    pub fn confirm_inbox(&mut self) -> Vec<Effect> {
        if self.modal != Some(Modal::InboxConfirm) {
            return Vec::new();
        }
        self.modal = None;
        self.toggle_inbox()
    }

    /// Opens the folder picker to change the inbox destination while the inbox is off or errored.
    pub fn request_change_inbox_folder(&self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || self.inbox.is_live_job() {
            return Vec::new();
        }
        let directory = self
            .inbox
            .folder
            .clone()
            .or_else(|| settings::initial_destination(&self.settings));
        vec![Effect::OpenFolderDialog {
            purpose: FolderPurpose::ChangeInboxFolder,
            directory,
        }]
    }

    /// Retries starting the inbox after an error (`SlotBusy`, `Destination`, etc.).
    pub fn retry_inbox(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || self.peers.is_empty() {
            return Vec::new();
        }
        let folder = match &self.inbox.status {
            InboxStatus::Error { folder, .. } => folder.clone(),
            _ => return Vec::new(),
        };
        self.start_inbox(folder)
    }

    pub fn toggle_inbox_details(&mut self) {
        self.inbox.details_expanded = !self.inbox.details_expanded;
    }

    pub fn copy_inbox_details(&mut self) -> Vec<Effect> {
        let InboxStatus::Error { notice, .. } = &self.inbox.status else {
            return Vec::new();
        };
        let details = notice.details.clone();
        self.status_banner = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    fn start_inbox(&mut self, folder: PathBuf) -> Vec<Effect> {
        if self.quitting || self.inbox.is_live_job() || self.peers.is_empty() {
            return Vec::new();
        }
        let id = self.alloc_job_id();
        self.inbox.folder = Some(folder.clone());
        self.inbox.details_expanded = false;
        self.inbox.status = InboxStatus::Starting {
            job_id: id,
            folder: folder.clone(),
        };
        vec![
            Effect::StartJob {
                id,
                request: Request::Inbox { folder },
            },
            Effect::Announce(text::INBOX_STARTING.to_owned()),
        ]
    }

    /// Dismisses the persistent address-takeover warning banner.
    pub fn dismiss_takeover_warning(&mut self) {
        self.takeover_warning = None;
    }

    /// Toggles the `⋯` actions menu for a paired machine.
    pub fn toggle_peer_menu(&mut self, peer: String) {
        if self.quitting {
            return;
        }
        if self.open_peer_menu.as_deref() == Some(peer.as_str()) {
            self.open_peer_menu = None;
        } else {
            self.open_peer_menu = Some(peer);
        }
    }

    pub fn close_peer_menu(&mut self) {
        self.open_peer_menu = None;
    }

    /// Opens the dialog to rename this machine.
    pub fn open_rename_machine(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        let current = self
            .machine
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_default();
        self.open_peer_menu = None;
        let replaced = self.modal.is_some();
        self.modal = Some(Modal::RenameMachine {
            error: None,
            saving: false,
        });
        let mut effects = Vec::new();
        if replaced {
            effects.push(Effect::ClearCodeInput);
        }
        effects.push(Effect::SetRenameInput(current));
        effects.push(Effect::Focus("rename-input".into()));
        effects
    }

    /// Opens the dialog to rename a paired machine locally (disabled during pairing).
    pub fn open_rename_peer(&mut self, old_name: String) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || self.has_active_pairing() {
            return Vec::new();
        }
        self.open_peer_menu = None;
        let replaced = self.modal.is_some();
        self.modal = Some(Modal::RenamePeer {
            old_name: old_name.clone(),
            error: None,
            saving: false,
        });
        let mut effects = Vec::new();
        if replaced {
            effects.push(Effect::ClearCodeInput);
        }
        effects.push(Effect::SetRenameInput(old_name));
        effects.push(Effect::Focus("rename-input".into()));
        effects
    }

    /// Clears inline validation errors while editing a rename modal.
    pub fn clear_rename_error(&mut self) {
        match &mut self.modal {
            Some(Modal::RenameMachine { error, .. }) | Some(Modal::RenamePeer { error, .. }) => {
                *error = None;
            }
            _ => {}
        }
    }

    /// Validates and submits the active `RenameMachine` or `RenamePeer` dialog.
    pub fn submit_rename(&mut self, raw_name: &str) -> Vec<Effect> {
        let trimmed = raw_name.trim();
        if let Err(err) = app::check_name(trimmed) {
            let safe = app::safe_text(&err);
            match &mut self.modal {
                Some(Modal::RenameMachine { error, .. })
                | Some(Modal::RenamePeer { error, .. }) => *error = Some(safe.clone()),
                _ => {}
            }
            return vec![Effect::Announce(safe)];
        }
        let pairing_active = self.has_active_pairing();
        let taken_peer = match &self.modal {
            Some(Modal::RenamePeer { old_name, .. }) => self
                .peers
                .iter()
                .find(|p| p.name == trimmed && p.name != old_name.as_str())
                .map(|p| p.short_key.clone()),
            _ => None,
        };
        match &mut self.modal {
            Some(Modal::RenameMachine { saving, error }) => {
                if *saving || self.quitting {
                    return Vec::new();
                }
                if self.machine.as_ref().is_some_and(|m| m.name == trimmed) {
                    self.modal = None;
                    return vec![Effect::ClearRenameInput];
                }
                *saving = true;
                *error = None;
                vec![Effect::RenameMachine(trimmed.to_owned())]
            }
            Some(Modal::RenamePeer {
                old_name,
                saving,
                error,
            }) => {
                if *saving || pairing_active || self.quitting {
                    return Vec::new();
                }
                let old = old_name.clone();
                if old == trimmed {
                    self.modal = None;
                    return vec![Effect::ClearRenameInput];
                }
                if let Some(short_key) = taken_peer {
                    let msg = text::peer_name_taken(&app::safe_text(trimmed), &short_key);
                    *error = Some(msg.clone());
                    return vec![Effect::Announce(msg)];
                }
                *saving = true;
                *error = None;
                vec![Effect::RenamePeer {
                    old,
                    new: trimmed.to_owned(),
                }]
            }
            _ => Vec::new(),
        }
    }

    /// Applies the async result of `Toolbox::rename_machine`.
    pub fn on_machine_renamed(
        &mut self,
        new_name: String,
        result: Result<(), Failure>,
    ) -> Vec<Effect> {
        let matches_modal = matches!(self.modal, Some(Modal::RenameMachine { saving: true, .. }));
        match result {
            Ok(()) => {
                let safe = app::safe_text(&new_name);
                if let Some(machine) = &mut self.machine {
                    machine.name = safe.clone();
                }
                let mut effects = Vec::new();
                if matches_modal {
                    self.modal = None;
                    effects.push(Effect::ClearRenameInput);
                }
                effects.push(Effect::Announce(text::machine_renamed_announcement(&safe)));
                effects
            }
            Err(failure) => {
                let notice = describe_failure(&failure);
                let msg = notice.message.clone();
                if matches_modal
                    && let Some(Modal::RenameMachine { error, saving }) = &mut self.modal
                {
                    *saving = false;
                    *error = Some(msg.clone());
                }
                vec![Effect::Announce(msg)]
            }
        }
    }

    /// Applies the async result of `Toolbox::rename_peer`.
    pub fn on_peer_renamed(
        &mut self,
        old_name: String,
        new_name: String,
        result: Result<(), Failure>,
    ) -> Vec<Effect> {
        let matches_modal = matches!(
            &self.modal,
            Some(Modal::RenamePeer {
                old_name: modal_old,
                saving: true,
                ..
            }) if *modal_old == old_name
        );
        match result {
            Ok(()) => {
                let mut effects = Vec::new();
                if matches_modal {
                    self.modal = None;
                    effects.push(Effect::ClearRenameInput);
                }
                let safe_new = app::safe_text(&new_name);
                self.invalidate_peer_alias(&old_name);
                if let Some(peer) = self.peers.iter_mut().find(|peer| peer.name == old_name) {
                    peer.name = safe_new.clone();
                }
                if self.chat.selected_peer.as_deref() == Some(old_name.as_str()) {
                    self.chat.selected_peer = Some(safe_new.clone());
                }
                if self.diagnostics.selected_peer.as_deref() == Some(old_name.as_str()) {
                    self.diagnostics.selected_peer = Some(safe_new.clone());
                }
                for selection in [&mut self.files.target, &mut self.files.source] {
                    if selection.as_deref() == Some(old_name.as_str()) {
                        *selection = Some(safe_new.clone());
                    }
                }
                if let Some(ChatStartMode::ConnectPeer { peer }) = &mut self.chat.last_start
                    && *peer == old_name
                {
                    *peer = safe_new.clone();
                }
                let msg = text::peer_renamed_announcement(&app::safe_text(&old_name), &safe_new);
                effects.push(Effect::RefreshPeers);
                effects.push(Effect::Announce(msg));
                effects
            }
            Err(failure) => {
                let notice = describe_failure(&failure);
                let msg = notice.message.clone();
                if matches_modal
                    && let Some(Modal::RenamePeer { error, saving, .. }) = &mut self.modal
                {
                    *saving = false;
                    *error = Some(msg.clone());
                }
                vec![Effect::Announce(msg)]
            }
        }
    }

    /// Opens the peer removal confirmation dialog (disabled during pairing).
    pub fn open_remove_peer(&mut self, name: String) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || self.has_active_pairing() {
            return Vec::new();
        }
        self.open_peer_menu = None;
        let replaced = self.modal.is_some();
        self.modal = Some(Modal::RemovePeer {
            name,
            error: None,
            removing: false,
        });
        let mut effects = Vec::new();
        if replaced {
            effects.push(Effect::ClearCodeInput);
        }
        effects.push(Effect::Focus("remove-peer-cancel".into()));
        effects
    }

    /// Answers the peer removal confirmation dialog (`true` = remove, `false` = cancel).
    pub fn answer_remove_peer(&mut self, remove: bool) -> Vec<Effect> {
        if !matches!(self.modal, Some(Modal::RemovePeer { .. })) {
            return Vec::new();
        }
        #[cfg(test)]
        {
            self.last_remove_confirmed = Some(remove);
        }
        if !remove {
            self.modal = None;
            return Vec::new();
        }
        if self.has_active_pairing() {
            return Vec::new();
        }
        if let Some(Modal::RemovePeer {
            name,
            error,
            removing,
        }) = &mut self.modal
        {
            if *removing {
                return Vec::new();
            }
            *removing = true;
            *error = None;
            return vec![Effect::RemovePeer(name.clone())];
        }
        Vec::new()
    }

    /// Applies the async result of `Toolbox::remove_peer`.
    pub fn on_peer_removed(&mut self, name: String, result: Result<(), Failure>) -> Vec<Effect> {
        let matches_modal = matches!(
            &self.modal,
            Some(Modal::RemovePeer {
                name: modal_name,
                removing: true,
                ..
            }) if *modal_name == name
        );
        match result {
            Ok(()) => {
                if matches_modal {
                    self.modal = None;
                }
                self.invalidate_peer_alias(&name);
                let peers = self
                    .peers
                    .iter()
                    .filter(|peer| peer.name != name)
                    .cloned()
                    .collect();
                self.on_peers_refreshed(peers);
                let msg = text::peer_removed_announcement(&app::safe_text(&name));
                vec![Effect::RefreshPeers, Effect::Announce(msg)]
            }
            Err(failure) => {
                let notice = describe_failure(&failure);
                let msg = notice.message.clone();
                if matches_modal
                    && let Some(Modal::RemovePeer {
                        error, removing, ..
                    }) = &mut self.modal
                {
                    *removing = false;
                    *error = Some(msg.clone());
                }
                vec![Effect::Announce(msg)]
            }
        }
    }

    /// Evaluates a window-close or app-quit request.
    /// Returns `(close_now, effects)`:
    /// - Idle with no live jobs -> `(true, [])` (window closes immediately).
    /// - Idle inbox only (no running transfers/pairings/incoming) -> stops inbox silently and closes on finish (or 5s).
    /// - Active operations -> opens `Modal::QuitConfirm` and defers closing.
    pub fn on_close_requested(&mut self, now: f64) -> (bool, Vec<Effect>) {
        self.clock = now;
        if self.quitting {
            return (!self.has_any_live_job(), Vec::new());
        }
        let active = self.active_operations();
        if active.total() > 0 {
            self.open_peer_menu = None;
            let had_other_modal =
                self.modal.is_some() && !matches!(self.modal, Some(Modal::QuitConfirm { .. }));
            self.modal = Some(Modal::QuitConfirm { active });
            let mut effects = Vec::new();
            if had_other_modal {
                effects.push(Effect::ClearCodeInput);
                effects.push(Effect::ClearRenameInput);
            }
            effects.push(Effect::Focus("quit-cancel".into()));
            return (false, effects);
        }
        if self.has_any_live_job() {
            let effects = self.begin_quitting(now);
            return (false, effects);
        }
        // Cancel any open startup passphrase prompt cleanly before closing.
        while let Some(q) = self.questions.pop_front() {
            q.cancel();
        }
        (true, Vec::new())
    }

    /// Answers the quit confirmation modal (`true` = stop all jobs and quit, `false` = cancel).
    pub fn answer_quit(&mut self, quit: bool, now: f64) -> Vec<Effect> {
        if !matches!(self.modal, Some(Modal::QuitConfirm { .. })) {
            return Vec::new();
        }
        #[cfg(test)]
        {
            self.last_quit_confirmed = Some(quit);
        }
        self.modal = None;
        if !quit {
            // The question hidden behind this dialog is shown again, with what was typed.
            return self
                .questions
                .front()
                .and_then(PendingQuestion::focus_key)
                .map(|key| Effect::Focus(key.into()))
                .into_iter()
                .collect();
        }
        self.begin_quitting(now)
    }

    fn begin_quitting(&mut self, now: f64) -> Vec<Effect> {
        self.clock = now;
        self.quitting = true;
        self.open_peer_menu = None;
        self.modal = None;
        self.own_numbers.clear();
        let mut effects = Vec::new();

        // Cancel all pending interactive questions so no job blocks waiting for a Reply.
        while let Some(q) = self.questions.pop_front() {
            match &q {
                PendingQuestion::Passphrase { .. } => effects.push(Effect::ClearPassphraseInput),
                PendingQuestion::Number { .. } => effects.push(Effect::ClearNumberInput),
                PendingQuestion::PeerName { .. } => effects.push(Effect::ClearNameInput),
                PendingQuestion::Replace { .. } => {}
            }
            q.cancel();
        }

        // Stop every live transfer/pairing job.
        for entry in &mut self.transfers {
            if matches!(entry.kind, TransferKind::InboxIncoming { .. }) {
                continue;
            }
            if let TransferStatus::Running {
                stopping,
                code,
                code_expires_at,
                code_not_visible,
                ..
            } = &mut entry.status
            {
                *code = None;
                *code_expires_at = None;
                *code_not_visible = false;
                if !*stopping {
                    *stopping = true;
                    effects.push(Effect::StopJob(entry.id));
                }
            }
        }

        // Stop the inbox job if alive (whether waiting or receiving).
        match self.inbox.status.clone() {
            InboxStatus::Starting { job_id, folder }
            | InboxStatus::Waiting { job_id, folder }
            | InboxStatus::Receiving { job_id, folder, .. } => {
                self.inbox.status = InboxStatus::Stopping { job_id, folder };
                effects.push(Effect::StopJob(job_id));
            }
            InboxStatus::Stopping { .. } | InboxStatus::Off | InboxStatus::Error { .. } => {}
        }

        // Stop any live chat session cleanly (sends Quit to the peer before closing).
        self.chat.stop_live(&mut effects);

        // Stop any running diagnostic servers or client probes cleanly.
        self.diagnostics.stop_all_live(&mut effects);

        if !self.has_any_live_job() {
            self.quit_deadline = None;
            effects.push(Effect::CloseWindow);
        } else {
            self.quit_deadline = Some(now + QUIT_TIMEOUT_SECS);
            effects.push(Effect::ScheduleQuitTimeout);
        }
        effects
    }

    /// Validates the code locally via `Code::parse` and starts `Request::ReceiveWithCode`.
    pub fn submit_receive_code(&mut self, raw_code: &str) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        let code = match Code::parse(raw_code) {
            Ok(code) => code,
            Err(_) => {
                self.files.code_error = Some(text::CODE_INVALID_ERROR.to_owned());
                return vec![Effect::Announce(text::CODE_INVALID_ERROR.to_owned())];
            }
        };

        let Some(folder) = self.files.folder.clone() else {
            self.files.folder_error = Some(text::DESTINATION_REQUIRED_ERROR.to_owned());
            return vec![Effect::Announce(
                text::DESTINATION_REQUIRED_ERROR.to_owned(),
            )];
        };
        self.files.code_error = None;
        let mut effects = self.remember_destination(folder.clone());
        effects.push(Effect::ClearReceiveInput);
        let id = self.alloc_job_id();
        self.transfers.insert(
            0,
            TransferEntry {
                id,
                kind: TransferKind::ReceiveWithCode {
                    code: Some(code.clone()),
                    folder: folder.clone(),
                },
                title: text::RECEIVING_WITH_CODE_TITLE.to_owned(),
                status: TransferStatus::Running {
                    step: Step::Registering,
                    code: None,
                    code_expires_at: None,
                    code_not_visible: false,
                    done: 0,
                    total: 0,
                    stopping: false,
                },
                details_expanded: false,
                info_note: None,
            },
        );
        effects.push(self.show_transfer(id));
        effects.push(Effect::StartJob {
            id,
            request: Request::ReceiveWithCode { code, folder },
        });
        effects
    }

    /// Clears inline code validation errors as the user edits the code field.
    pub fn clear_modal_code_error(&mut self) {
        if let Some(Modal::Pair { code_error, .. }) = &mut self.modal {
            *code_error = None;
        }
    }

    /// Opens the Pair modal (at most one pairing runs at once).
    pub fn open_pair_modal(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        if self.has_active_pairing() {
            return self.show_status(text::PAIR_ALREADY_RUNNING);
        }
        self.modal = Some(Modal::Pair {
            mode: PairMode::Choose,
            code_error: None,
        });
        vec![
            Effect::ClearCodeInput,
            Effect::Focus("pair-create-button".into()),
        ]
    }

    /// Switches the Pair modal to the "Type a code" input mode.
    pub fn select_pair_type_code(&mut self) -> Vec<Effect> {
        if let Some(Modal::Pair { mode, code_error }) = &mut self.modal {
            *mode = PairMode::TypeCode;
            *code_error = None;
            return vec![
                Effect::ClearCodeInput,
                Effect::Focus("pair-code-input".into()),
            ];
        }
        Vec::new()
    }

    /// Starts pairing by creating a new one-use code.
    pub fn start_pair_create_code(&mut self) -> Vec<Effect> {
        if self.has_active_pairing() {
            self.modal = None;
            return Vec::new();
        }
        self.modal = None;
        self.start_pair_job(None)
    }

    /// Validates the typed pairing code locally via `Code::parse` and starts pairing.
    pub fn submit_pair_code(&mut self, raw_code: &str) -> Vec<Effect> {
        if self.has_active_pairing() {
            self.modal = None;
            return vec![Effect::ClearCodeInput];
        }
        let code = match Code::parse(raw_code) {
            Ok(code) => code,
            Err(_) => {
                if let Some(Modal::Pair { code_error, .. }) = &mut self.modal {
                    *code_error = Some(text::CODE_INVALID_ERROR.to_owned());
                }
                return vec![Effect::Announce(text::CODE_INVALID_ERROR.to_owned())];
            }
        };
        self.modal = None;
        let mut effects = vec![Effect::ClearCodeInput];
        effects.extend(self.start_pair_job(Some(code)));
        effects
    }

    fn start_pair_job(&mut self, code: Option<Code>) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        if self.has_active_pairing() {
            return self.show_status(text::PAIR_ALREADY_RUNNING);
        }
        self.open_peer_menu = None;
        if matches!(
            self.modal,
            Some(Modal::RenamePeer { .. } | Modal::RemovePeer { .. })
        ) {
            self.modal = None;
        }
        let id = self.alloc_job_id();
        let typed_code = code.clone();
        self.transfers.insert(
            0,
            TransferEntry {
                id,
                kind: TransferKind::Pair {
                    creating_code: typed_code.is_none(),
                    typed_code,
                },
                title: text::PAIRING_TITLE.to_owned(),
                status: TransferStatus::Running {
                    step: Step::Registering,
                    code: None,
                    code_expires_at: None,
                    code_not_visible: false,
                    done: 0,
                    total: 0,
                    stopping: false,
                },
                details_expanded: false,
                info_note: None,
            },
        );
        vec![
            self.show_transfer(id),
            Effect::StartJob {
                id,
                request: Request::Pair { code },
            },
        ]
    }

    /// Closes any open non-question modal and clears transient inputs.
    pub fn close_modal(&mut self) -> Vec<Effect> {
        match self.modal.take() {
            Some(Modal::RenameMachine { .. } | Modal::RenamePeer { .. }) => {
                vec![Effect::ClearRenameInput]
            }
            Some(Modal::Pair { .. }) => {
                vec![Effect::ClearCodeInput]
            }
            Some(Modal::RemovePeer { .. }) => {
                #[cfg(test)]
                {
                    self.last_remove_confirmed = Some(false);
                }
                Vec::new()
            }
            Some(Modal::QuitConfirm { .. }) => {
                #[cfg(test)]
                {
                    self.last_quit_confirmed = Some(false);
                }
                Vec::new()
            }
            Some(_) => Vec::new(),
            None => Vec::new(),
        }
    }

    /// Requests cooperative shutdown of a running job and cancels any queued questions for it.
    pub fn stop_transfer(&mut self, id: JobId) -> Vec<Effect> {
        let Some(entry) = self.transfers.iter_mut().find(|t| t.id == id) else {
            return Vec::new();
        };
        if !entry.can_stop_individually() {
            return Vec::new();
        }
        let TransferStatus::Running {
            stopping,
            code,
            code_expires_at,
            code_not_visible,
            ..
        } = &mut entry.status
        else {
            return Vec::new();
        };
        if *stopping {
            return Vec::new();
        }
        *stopping = true;
        *code = None;
        *code_expires_at = None;
        *code_not_visible = false;
        let mut effects = vec![Effect::StopJob(id)];
        self.forget_own_number(id);
        self.cancel_questions_for_job(id, &mut effects);
        effects
    }

    /// Copies the generated one-use code of a running transfer via `Tx::copy_secret` (2 min clear).
    pub fn copy_transfer_code(&mut self, id: JobId) -> Vec<Effect> {
        let Some(entry) = self.transfers.iter_mut().find(|t| t.id == id) else {
            return Vec::new();
        };
        let TransferStatus::Running {
            code: Some(code), ..
        } = &entry.status
        else {
            return Vec::new();
        };
        let code = code.clone();
        entry.info_note = Some(text::CODE_COPIED_NOTE.to_owned());
        vec![
            Effect::CopySecret(code),
            Effect::Announce(text::CODE_COPIED_NOTE.to_owned()),
        ]
    }

    /// Reveals a finished reception's item in the system file manager (never opens the file).
    pub fn reveal_transfer(&self, id: JobId) -> Vec<Effect> {
        let Some(entry) = self.transfers.iter().find(|t| t.id == id) else {
            return Vec::new();
        };
        match &entry.status {
            TransferStatus::Done(TransferOutcome::Received { path, .. })
            | TransferStatus::Done(TransferOutcome::ReceivedFromPeer { path, .. })
            | TransferStatus::Done(TransferOutcome::InboxReceived { path, .. }) => {
                vec![Effect::RevealPath(path.clone())]
            }
            _ => Vec::new(),
        }
    }

    /// Reports a non-fatal failure when revealing a received path in the file manager.
    pub fn on_reveal_failed(&mut self) -> Vec<Effect> {
        self.show_status(text::REVEAL_FAILED)
    }

    /// Reports that the system file or folder chooser could not open.
    pub fn on_dialog_failed(&mut self, folder: bool) -> Vec<Effect> {
        let message = if folder {
            text::FOLDER_DIALOG_FAILED
        } else {
            text::FILE_DIALOG_FAILED
        };
        if self.tab == MainTab::Files
            && matches!(self.files.mode, FileMode::Receive | FileMode::Fetch)
            && !self.transfers_open
            && folder
        {
            self.files.folder_error = Some(message.to_owned());
            return vec![Effect::Announce(message.to_owned())];
        }
        self.show_status(message)
    }

    /// Copies the command that gives this machine a new address.
    pub fn copy_rotate_command(&mut self) -> Vec<Effect> {
        let mut effects = vec![Effect::CopyText(text::ROTATE_ADDRESS_COMMAND.to_owned())];
        effects.extend(self.show_status(text::COMMAND_COPIED));
        effects
    }

    /// Toggles the Details block on a failed transfer row.
    pub fn toggle_transfer_details(&mut self, id: JobId) {
        if let Some(entry) = self.transfers.iter_mut().find(|t| t.id == id) {
            entry.details_expanded = !entry.details_expanded;
        }
    }

    /// Copies redacted failure details for a transfer row via plain clipboard `Tx::copy`.
    pub fn copy_transfer_details(&mut self, id: JobId) -> Vec<Effect> {
        let Some(entry) = self.transfers.iter_mut().find(|t| t.id == id) else {
            return Vec::new();
        };
        let TransferStatus::Failed { notice, .. } = &entry.status else {
            return Vec::new();
        };
        let details = notice.details.clone();
        entry.info_note = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    /// Removes a completed or failed transfer row from the list.
    pub fn dismiss_transfer(&mut self, id: JobId) {
        self.transfers.retain(|t| t.id != id || t.is_running());
        if !self.transfers.iter().any(|t| t.id == id) {
            self.invalidated_peer_jobs.remove(&id);
        }
    }

    fn invalidate_peer_alias(&mut self, alias: &str) {
        match &self.diagnostics.ping_run {
            PingRunState::Running { peer, job_id, .. } if peer == alias => {
                self.invalidated_peer_jobs.insert(*job_id);
            }
            PingRunState::Done { peer, .. } | PingRunState::Error { peer, .. } if peer == alias => {
                self.diagnostics.ping_run = PingRunState::Idle;
                if self.modal
                    == Some(Modal::DiagResults {
                        test: Diagnostic::Ping,
                    })
                {
                    self.modal = None;
                }
            }
            _ => {}
        }
        match &self.diagnostics.bench_run {
            BenchRunState::Running { peer, job_id, .. } if peer == alias => {
                self.invalidated_peer_jobs.insert(*job_id);
            }
            BenchRunState::Done { peer, .. } | BenchRunState::Error { peer, .. }
                if peer == alias =>
            {
                self.diagnostics.bench_run = BenchRunState::Idle;
                if self.modal
                    == Some(Modal::DiagResults {
                        test: Diagnostic::Bench,
                    })
                {
                    self.modal = None;
                }
            }
            _ => {}
        }
        self.invalidated_peer_jobs
            .extend(self.transfers.iter().filter_map(|entry| match &entry.kind {
                TransferKind::SendToPeer { peer, .. }
                | TransferKind::ReceiveFromPeer { peer, .. }
                    if peer == alias =>
                {
                    Some(entry.id)
                }
                _ => None,
            }));
    }

    pub fn retry_target_unavailable(&self, id: JobId) -> bool {
        self.invalidated_peer_jobs.contains(&id)
    }

    /// Resumes an interrupted or stopped reception from its kept data: with the same code,
    /// or by fetching the same item again.
    pub fn resume_transfer(&mut self, id: JobId) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        if self.retry_target_unavailable(id) {
            return self.show_status(text::TRANSFER_PEER_CHANGED);
        }
        let Some(entry) = self.transfers.iter().find(|t| t.id == id) else {
            return Vec::new();
        };
        if !entry.can_resume() {
            return Vec::new();
        }
        match entry.kind.clone() {
            TransferKind::ReceiveWithCode {
                code: Some(code),
                folder,
            } => self.restart_receive_with_code(id, code, folder),
            TransferKind::ReceiveFromPeer { peer, folder } => {
                self.dismiss_transfer(id);
                self.start_receive_from_peer(peer, folder)
            }
            _ => Vec::new(),
        }
    }

    fn restart_receive_with_code(
        &mut self,
        old_id: JobId,
        code: Code,
        folder: PathBuf,
    ) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        self.transfers.retain(|t| t.id != old_id);
        let id = self.alloc_job_id();
        self.transfers.insert(
            0,
            TransferEntry {
                id,
                kind: TransferKind::ReceiveWithCode {
                    code: Some(code.clone()),
                    folder: folder.clone(),
                },
                title: text::RECEIVING_WITH_CODE_TITLE.to_owned(),
                status: TransferStatus::Running {
                    step: Step::Registering,
                    code: None,
                    code_expires_at: None,
                    code_not_visible: false,
                    done: 0,
                    total: 0,
                    stopping: false,
                },
                details_expanded: false,
                info_note: None,
            },
        );
        vec![
            self.show_transfer(id),
            Effect::StartJob {
                id,
                request: Request::ReceiveWithCode { code, folder },
            },
        ]
    }

    pub fn open_discard_transfer(&mut self, id: JobId) {
        if !self.quitting
            && self.modal.is_none()
            && self
                .transfers
                .iter()
                .any(|entry| entry.id == id && entry.can_resume())
        {
            self.modal = Some(Modal::DiscardTransfer { id });
        }
    }

    pub fn confirm_discard_transfer(&mut self) -> Vec<Effect> {
        let Some(Modal::DiscardTransfer { id }) = self.modal else {
            return Vec::new();
        };
        self.modal = None;
        self.discard_transfer(id)
    }

    /// Discards verified partial data kept by a stopped or interrupted reception.
    pub fn discard_transfer(&mut self, id: JobId) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        let Some(entry) = self.transfers.iter().find(|t| t.id == id) else {
            return Vec::new();
        };
        if !entry.can_resume() {
            return Vec::new();
        }
        let kind = entry.kind.clone();
        if self
            .transfers
            .iter()
            .any(|entry| entry.is_running() && same_partial(&entry.kind, &kind))
        {
            return self.show_status(text::DISCARD_RECEIVING);
        }
        let effect = match kind.clone() {
            TransferKind::ReceiveWithCode {
                code: Some(code),
                folder,
            } => Effect::DiscardPartial { id, code, folder },
            TransferKind::ReceiveFromPeer { peer, folder } => {
                Effect::DiscardFetch { id, peer, folder }
            }
            _ => return Vec::new(),
        };
        for entry in self
            .transfers
            .iter_mut()
            .filter(|entry| entry.can_resume() && same_partial(&entry.kind, &kind))
        {
            if let TransferStatus::Failed { discarding, .. } = &mut entry.status {
                *discarding = true;
            }
        }
        vec![effect]
    }

    /// Applies the async result of `Toolbox::discard` or `Toolbox::discard_fetch`.
    pub fn on_discard_finished(&mut self, id: JobId, result: Result<(), Failure>) -> Vec<Effect> {
        let Some(entry) = self.transfers.iter().find(|t| t.id == id) else {
            return Vec::new();
        };
        let kind = entry.kind.clone();
        let error = result
            .err()
            .map(|failure| describe_failure(&failure).message);
        let message = error.as_deref().unwrap_or(text::DISCARDED_NOTE);
        for entry in self
            .transfers
            .iter_mut()
            .filter(|entry| same_partial(&entry.kind, &kind))
        {
            if let TransferStatus::Failed {
                kept_bytes,
                discarded,
                discarding,
                notice,
            } = &mut entry.status
                && *discarding
            {
                *discarding = false;
                if error.is_none() {
                    if let TransferKind::ReceiveWithCode { code, .. } = &mut entry.kind {
                        *code = None;
                    }
                    *kept_bytes = None;
                    *discarded = true;
                    if notice.action == Some(ErrorAction::Resume) {
                        notice.action = None;
                    }
                }
                entry.info_note = Some(message.to_owned());
            }
        }
        vec![Effect::Announce(message.to_owned())]
    }

    /// Executes the suggested recovery action button on a failed transfer row.
    pub fn trigger_transfer_action(&mut self, id: JobId, action: ErrorAction) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        if self.retry_target_unavailable(id)
            && matches!(
                action,
                ErrorAction::Resume
                    | ErrorAction::ChangeFolder
                    | ErrorAction::TryAgain
                    | ErrorAction::SendAgain
                    | ErrorAction::StartAgain
                    | ErrorAction::NewCode
                    | ErrorAction::UseCommandLine
            )
        {
            return self.show_status(text::TRANSFER_PEER_CHANGED);
        }
        match action {
            ErrorAction::Resume => self.resume_transfer(id),
            ErrorAction::CopyDetails => self.copy_transfer_details(id),
            ErrorAction::UseCommandLine => {
                if let Some(entry) = self.transfers.iter_mut().find(|t| t.id == id) {
                    let hint = match &entry.kind {
                        TransferKind::ReceiveFromPeer { peer, .. } => {
                            text::use_cli_peer_hint(&app::safe_text(peer))
                        }
                        _ => text::USE_CLI_HINT.to_owned(),
                    };
                    entry.info_note = Some(hint.clone());
                    return vec![Effect::Announce(hint)];
                }
                Vec::new()
            }
            ErrorAction::Pair => self.open_pair_modal(),
            ErrorAction::ChangeFolder => {
                let directory =
                    self.transfers
                        .iter()
                        .find(|t| t.id == id)
                        .and_then(|t| match &t.kind {
                            TransferKind::ReceiveWithCode { folder, .. }
                            | TransferKind::ReceiveFromPeer { folder, .. } => Some(folder.clone()),
                            _ => None,
                        });
                vec![Effect::OpenFolderDialog {
                    purpose: FolderPurpose::ChangeFailureDestination(id),
                    directory,
                }]
            }
            ErrorAction::NewCode | ErrorAction::StartAgain => {
                let kind = self
                    .transfers
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.kind.clone());
                match kind {
                    Some(TransferKind::Pair { .. }) => {
                        if self.has_active_pairing() {
                            return self.show_status(text::PAIR_ALREADY_RUNNING);
                        }
                        self.dismiss_transfer(id);
                        self.open_pair_modal()
                    }
                    Some(TransferKind::SendWithCode { path, display_name }) => {
                        self.dismiss_transfer(id);
                        self.start_send_with_code(path, display_name)
                    }
                    Some(TransferKind::SendToPeer {
                        path,
                        display_name,
                        peer,
                    }) => {
                        self.dismiss_transfer(id);
                        self.start_send_to_peer(path, display_name, peer)
                    }
                    Some(TransferKind::OfferToPeers {
                        path,
                        display_name,
                        share,
                    }) => {
                        self.dismiss_transfer(id);
                        self.start_offer_to_peers(path, display_name, share)
                    }
                    Some(TransferKind::ReceiveFromPeer { peer, folder }) => {
                        self.dismiss_transfer(id);
                        self.start_receive_from_peer(peer, folder)
                    }
                    Some(TransferKind::ReceiveWithCode { .. }) => {
                        self.dismiss_transfer(id);
                        self.open_receive_code()
                    }
                    Some(TransferKind::InboxIncoming { .. }) | None => Vec::new(),
                }
            }
            ErrorAction::SendWithCode => {
                let kind = self
                    .transfers
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.kind.clone());
                match kind {
                    Some(TransferKind::SendToPeer {
                        path, display_name, ..
                    })
                    | Some(TransferKind::OfferToPeers {
                        path, display_name, ..
                    })
                    | Some(TransferKind::SendWithCode { path, display_name }) => {
                        self.dismiss_transfer(id);
                        self.start_send_with_code(path, display_name)
                    }
                    _ => Vec::new(),
                }
            }
            ErrorAction::TryAgain | ErrorAction::SendAgain => {
                if let Some(effects) = self.correct_typed_code(id) {
                    return effects;
                }
                let kind = self
                    .transfers
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.kind.clone());
                match kind {
                    Some(TransferKind::Pair { creating_code, .. }) => {
                        if self.has_active_pairing() {
                            return self.show_status(text::PAIR_ALREADY_RUNNING);
                        }
                        self.dismiss_transfer(id);
                        if creating_code {
                            self.start_pair_job(None)
                        } else {
                            self.open_pair_modal()
                        }
                    }
                    Some(TransferKind::SendWithCode { path, display_name }) => {
                        self.dismiss_transfer(id);
                        self.start_send_with_code(path, display_name)
                    }
                    Some(TransferKind::SendToPeer {
                        path,
                        display_name,
                        peer,
                    }) => {
                        self.dismiss_transfer(id);
                        self.start_send_to_peer(path, display_name, peer)
                    }
                    Some(TransferKind::OfferToPeers {
                        path,
                        display_name,
                        share,
                    }) => {
                        self.dismiss_transfer(id);
                        self.start_offer_to_peers(path, display_name, share)
                    }
                    Some(TransferKind::ReceiveFromPeer { peer, folder }) => {
                        self.dismiss_transfer(id);
                        self.start_receive_from_peer(peer, folder)
                    }
                    Some(TransferKind::ReceiveWithCode {
                        code: Some(code),
                        folder,
                    }) => self.restart_receive_with_code(id, code, folder),
                    Some(TransferKind::ReceiveWithCode { code: None, .. }) => {
                        self.dismiss_transfer(id);
                        self.open_receive_code()
                    }
                    Some(TransferKind::InboxIncoming { .. }) | None => Vec::new(),
                }
            }
        }
    }

    /// When no machine answered a typed code, opens its dialog again with the same words
    /// so the user can correct them. `None` when this failure has no words to check.
    fn correct_typed_code(&mut self, id: JobId) -> Option<Vec<Effect>> {
        let entry = self.transfers.iter().find(|t| t.id == id)?;
        let TransferStatus::Failed { notice, .. } = &entry.status else {
            return None;
        };
        if notice.kind != FailureKind::NoAnswer {
            return None;
        }
        let (input, focus) = match entry.kind.clone() {
            TransferKind::ReceiveWithCode {
                code: Some(code),
                folder,
            } => {
                self.select_file_mode(FileMode::Receive);
                self.files.folder = Some(folder);
                (Effect::SetReceiveInput(code), "receive-code-input")
            }
            TransferKind::Pair {
                typed_code: Some(code),
                ..
            } => {
                if self.has_active_pairing() {
                    return Some(self.show_status(text::PAIR_ALREADY_RUNNING));
                }
                self.modal = Some(Modal::Pair {
                    mode: PairMode::TypeCode,
                    code_error: None,
                });
                (Effect::SetCodeInput(code), "pair-code-input")
            }
            _ => return None,
        };
        self.dismiss_transfer(id);
        Some(vec![input, Effect::Focus(focus.into())])
    }

    fn remember_own_number(&mut self, number: OwnNumber) {
        self.forget_own_number(number.job_id);
        self.own_numbers.push(number);
    }

    fn forget_own_number(&mut self, id: JobId) {
        self.own_numbers.retain(|number| number.job_id != id);
    }

    /// Processes an ordered [`Event`] from a running core `Job`.
    /// Events arriving after stop or completion are safely ignored (cancelling any `Question`).
    pub fn on_job_event(&mut self, id: JobId, event: Event, now: f64) -> Vec<Effect> {
        self.clock = now;
        if self.inbox.job_id() == Some(id) {
            return self.on_inbox_event(id, event);
        }
        if self.chat.owns_job(id) {
            return self.on_chat_job_event(id, event, now);
        }
        if self.diagnostics.owns_job(id) {
            return self.on_diagnostic_job_event(id, event);
        }
        let Some(index) = self.transfers.iter().position(|t| t.id == id) else {
            cancel_event_question(event);
            return Vec::new();
        };

        let (is_running, is_stopping) = match &self.transfers[index].status {
            TransferStatus::Running { stopping, .. } => (true, *stopping),
            _ => (false, false),
        };
        if !is_running {
            cancel_event_question(event);
            return Vec::new();
        }

        // Any later step means that both numbers were checked, or that the check failed.
        if matches!(event, Event::Step(_) | Event::Ask(_) | Event::Finished(_)) {
            self.forget_own_number(id);
        }
        match event {
            Event::Finished(result) => {
                let mut effects = Vec::new();
                self.cancel_questions_for_job(id, &mut effects);
                match result {
                    Ok(outcome) => {
                        let (mapped, announcement, refresh_peers) = match outcome {
                            Outcome::Paired { peer, confirmed } => {
                                let name = app::safe_text(&peer.name);
                                let msg = text::paired_summary(&name);
                                if let TransferKind::Pair { typed_code, .. } =
                                    &mut self.transfers[index].kind
                                {
                                    *typed_code = None;
                                }
                                (
                                    TransferOutcome::Paired {
                                        peer_name: name,
                                        confirmed,
                                    },
                                    msg,
                                    true,
                                )
                            }
                            Outcome::SentWithCode { name, files, bytes } => {
                                let safe_name = app::safe_text(&name);
                                self.transfers[index].title = safe_name.clone();
                                (
                                    TransferOutcome::SentWithCode {
                                        name: safe_name,
                                        files,
                                        bytes,
                                    },
                                    text::SENT_WITH_CODE_DONE.to_owned(),
                                    false,
                                )
                            }
                            Outcome::Received {
                                names,
                                folder,
                                path,
                                files,
                                bytes,
                            } => {
                                let name = names
                                    .first()
                                    .map(|n| app::safe_text(n))
                                    .unwrap_or_else(|| safe_path_name(&path));
                                let msg = text::received_summary(
                                    &name,
                                    &app::format_file_count(files),
                                    &app::format_size(bytes),
                                );
                                self.transfers[index].title = name.clone();
                                // Drop the one-use code from memory once the transfer finishes.
                                if let TransferKind::ReceiveWithCode { code, .. } =
                                    &mut self.transfers[index].kind
                                {
                                    *code = None;
                                }
                                (
                                    TransferOutcome::Received {
                                        name,
                                        folder,
                                        path,
                                        files,
                                        bytes,
                                    },
                                    msg,
                                    false,
                                )
                            }
                            Outcome::SentToPeer {
                                peer,
                                name,
                                files,
                                bytes,
                                identical,
                            } => {
                                let safe_peer = app::safe_text(&peer);
                                let safe_name = app::safe_text(&name);
                                let msg = if identical {
                                    text::sent_to_peer_identical(&safe_peer, &safe_name)
                                } else {
                                    text::sent_to_peer_done(&safe_peer, &safe_name)
                                };
                                self.transfers[index].title =
                                    text::send_to_peer_title(&safe_name, &safe_peer);
                                (
                                    TransferOutcome::SentToPeer {
                                        peer: safe_peer,
                                        name: safe_name,
                                        files,
                                        bytes,
                                        identical,
                                    },
                                    msg,
                                    false,
                                )
                            }
                            Outcome::OfferedToPeer {
                                peer,
                                name,
                                files,
                                bytes,
                                identical,
                                share,
                            } => {
                                let safe_name = app::safe_text(&name);
                                let safe_peer = peer.map(|p| app::safe_text(&p));
                                let msg = match &safe_peer {
                                    Some(p) => {
                                        text::offer_delivered_summary(p, &safe_name, identical)
                                    }
                                    None => text::offer_stopped_summary(&safe_name, share),
                                };
                                (
                                    TransferOutcome::OfferedToPeer {
                                        peer: safe_peer,
                                        name: safe_name,
                                        files,
                                        bytes,
                                        identical,
                                        share,
                                    },
                                    msg,
                                    false,
                                )
                            }
                            Outcome::ReceivedFromPeer {
                                peer,
                                names,
                                folder,
                                path,
                                files,
                                bytes,
                                identical,
                            } => {
                                let safe_peer = app::safe_text(&peer);
                                let name = names
                                    .first()
                                    .map(|n| app::safe_text(n))
                                    .unwrap_or_else(|| safe_path_name(&path));
                                let msg = if identical {
                                    text::fetched_identical_summary(&safe_peer, &name)
                                } else {
                                    text::fetched_from_peer_summary(
                                        &safe_peer,
                                        &name,
                                        &app::format_file_count(files),
                                        &app::format_size(bytes),
                                    )
                                };
                                self.transfers[index].title = name.clone();
                                (
                                    TransferOutcome::ReceivedFromPeer {
                                        peer: safe_peer,
                                        name,
                                        folder,
                                        path,
                                        files,
                                        bytes,
                                        identical,
                                    },
                                    msg,
                                    false,
                                )
                            }
                            Outcome::InboxStopped
                            | Outcome::RelayChecked(_)
                            | Outcome::PingStopped
                            | Outcome::PingDone { .. }
                            | Outcome::BenchStopped
                            | Outcome::BenchDone { .. }
                            | Outcome::ChatEnded { .. } => {
                                return effects;
                            }
                        };
                        self.transfers[index].status = TransferStatus::Done(mapped);
                        self.transfers[index].info_note = None;
                        effects.push(Effect::Announce(announcement));
                        if refresh_peers {
                            effects.push(Effect::RefreshPeers);
                        }
                    }
                    Err(failure) => {
                        let kept_bytes = match failure.kind {
                            FailureKind::Lost { kept }
                            | FailureKind::TimedOut { kept }
                            | FailureKind::Stopped { kept } => kept,
                            _ => None,
                        };
                        // Clear the held code unless resumable data was kept or retryable.
                        if kept_bytes.is_none()
                            && matches!(
                                failure.kind,
                                FailureKind::WrongCode
                                    | FailureKind::NumberRefused
                                    | FailureKind::NumberSkipped
                                    | FailureKind::CodeExpired
                                    | FailureKind::CodeMismatch
                                    | FailureKind::OtherStopped
                                    | FailureKind::PairingInterrupted
                                    | FailureKind::NamesRefused { .. }
                                    | FailureKind::TooLarge
                                    | FailureKind::SenderStopped
                                    | FailureKind::DestinationCodeUsed
                                    | FailureKind::TimedOut { kept: None }
                                    | FailureKind::Stopped { kept: None }
                            )
                            && let TransferKind::ReceiveWithCode { code, .. }
                            | TransferKind::Pair {
                                typed_code: code, ..
                            } = &mut self.transfers[index].kind
                        {
                            *code = None;
                        }
                        let notice = describe_failure(&failure);
                        let announcement = notice.message.clone();
                        self.transfers[index].status = TransferStatus::Failed {
                            notice,
                            kept_bytes,
                            discarded: false,
                            discarding: false,
                        };
                        self.transfers[index].info_note = None;
                        effects.push(Effect::Announce(announcement));
                    }
                }
                if self.quitting && !self.has_any_live_job() {
                    self.quit_deadline = None;
                    effects.push(Effect::CloseWindow);
                }
                effects
            }
            // Ignore all non-Finished events once stopping was requested; cancel any stray question.
            other if is_stopping => {
                cancel_event_question(other);
                Vec::new()
            }
            Event::Step(step) => {
                // The core repeats this step for every failed retry.
                let lost_again = matches!(
                    self.transfers[index].status,
                    TransferStatus::Running {
                        step: Step::Reconnecting,
                        ..
                    }
                );
                if let TransferStatus::Running {
                    step: current,
                    code,
                    code_expires_at,
                    code_not_visible,
                    done,
                    total,
                    ..
                } = &mut self.transfers[index].status
                {
                    *current = step;
                    if step == Step::WaitingForPeer {
                        *done = 0;
                        *total = 0;
                    }
                    if matches!(
                        step,
                        Step::Connecting
                            | Step::Transferring
                            | Step::Reconnecting
                            | Step::Publishing
                    ) {
                        // Drop generated code from memory once pairing completed and transfer began.
                        *code = None;
                        *code_expires_at = None;
                        *code_not_visible = false;
                    }
                }
                if step == Step::Reconnecting && !lost_again {
                    return vec![Effect::Announce(text::STEP_RECONNECTING.to_owned())];
                }
                Vec::new()
            }
            Event::Code(code) => {
                if let TransferStatus::Running {
                    code: slot,
                    code_expires_at,
                    ..
                } = &mut self.transfers[index].status
                {
                    *slot = Some(code);
                    *code_expires_at = Some(now + CODE_TIMEOUT_SECS);
                    self.last_countdown_tick = Some(now.max(0.0).floor() as u64);
                }
                let mut effects = vec![
                    Effect::ScheduleCountdownTick,
                    Effect::Announce(text::CODE_READY_ANNOUNCEMENT.to_owned()),
                ];
                // The code makes the row taller: keep all of it visible.
                if self.transfers_open {
                    effects.push(Effect::ScrollTo(format!("transfer-{id}")));
                }
                effects
            }
            Event::Progress { done, total } => {
                if let TransferStatus::Running {
                    done: d, total: t, ..
                } = &mut self.transfers[index].status
                {
                    *d = done;
                    *t = total;
                }
                Vec::new()
            }
            Event::Warning(warning) => match warning {
                Warning::CodeNotVisible => {
                    if let TransferStatus::Running {
                        code_not_visible, ..
                    } = &mut self.transfers[index].status
                    {
                        *code_not_visible = true;
                        return vec![Effect::Announce(text::CODE_NOT_VISIBLE_WARNING.to_owned())];
                    }
                    Vec::new()
                }
                Warning::CodeVisible => {
                    if let TransferStatus::Running {
                        code_not_visible, ..
                    } = &mut self.transfers[index].status
                    {
                        *code_not_visible = false;
                    }
                    Vec::new()
                }
                Warning::CodeEnded { .. } => Vec::new(),
                Warning::AddressTaken { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    let msg = text::takeover_taken(&safe_slot);
                    self.takeover_warning = Some(TakeoverWarning {
                        slot: safe_slot,
                        restored: false,
                    });
                    vec![Effect::Announce(msg)]
                }
                Warning::AddressRestored { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    if let Some(warn) = &mut self.takeover_warning
                        && warn.slot == safe_slot
                    {
                        warn.restored = true;
                        let msg = text::takeover_restored(&warn.slot);
                        return vec![Effect::Announce(msg)];
                    }
                    Vec::new()
                }
            },
            Event::Ask(question) => {
                let operation = self.transfers[index].title.clone();
                let was_empty = self.questions.is_empty();
                let mut effects = Vec::new();
                match question {
                    Question::Number {
                        mine,
                        attempts_left,
                        reply,
                    } => {
                        self.questions.push_back(PendingQuestion::Number {
                            job_id: id,
                            operation,
                            mine: app::safe_text(&mine),
                            attempts_left,
                            reply: Some(reply),
                        });
                        if was_empty {
                            effects.push(Effect::ClearNumberInput);
                            effects.push(Effect::Focus("number-input".into()));
                            effects.push(Effect::Announce(
                                text::NUMBER_PROMPT_ANNOUNCEMENT.to_owned(),
                            ));
                        }
                    }
                    Question::Replace {
                        folder,
                        replaced,
                        merged,
                        reply,
                    } => {
                        self.questions.push_back(PendingQuestion::Replace {
                            job_id: id,
                            operation,
                            folder: app::safe_text(&folder.display().to_string()),
                            replaced: replaced
                                .iter()
                                .map(|p| app::safe_text(&p.display().to_string()))
                                .collect(),
                            merged: merged
                                .iter()
                                .map(|p| app::safe_text(&p.display().to_string()))
                                .collect(),
                            reply: Some(reply),
                        });
                        if was_empty {
                            effects.push(Effect::Focus("replace-cancel".into()));
                            effects.push(Effect::Announce(
                                text::REPLACE_PROMPT_ANNOUNCEMENT.to_owned(),
                            ));
                        }
                    }
                    Question::PeerName {
                        issue,
                        reason,
                        reply,
                    } => {
                        let announcement = peer_name_issue_message(&issue);
                        self.questions.push_back(PendingQuestion::PeerName {
                            job_id: id,
                            operation,
                            issue,
                            reason: app::safe_text(&reason),
                            validation_error: None,
                            reply: Some(reply),
                        });
                        if was_empty {
                            effects.push(Effect::ClearNameInput);
                            effects.push(Effect::Focus("peer-name-input".into()));
                            effects.push(Effect::Announce(announcement));
                        }
                    }
                    Question::Passphrase {
                        wrong_before,
                        reply,
                    } => {
                        self.questions.push_back(PendingQuestion::Passphrase {
                            generation: None,
                            job_id: Some(id),
                            wrong_before,
                            reply: Some(reply),
                        });
                        if was_empty {
                            effects.push(Effect::ClearPassphraseInput);
                            effects.push(Effect::Focus("passphrase-input".into()));
                            effects.push(Effect::Announce(
                                text::PASSPHRASE_PROMPT_ANNOUNCEMENT.to_owned(),
                            ));
                        }
                    }
                }
                effects
            }
            Event::Incoming(_) | Event::Diagnostic(_) | Event::Chat(_) => Vec::new(),
        }
    }

    // --- Diagnostics & Benchmarks ---

    pub fn start_relay_check(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready
            || self.quitting
            || matches!(self.diagnostics.relay, RelayCheckState::Running { .. })
            || self
                .machine
                .as_ref()
                .is_some_and(|m| m.relay == RelayInfo::DirectOnly)
        {
            return Vec::new();
        }
        let id = self.alloc_job_id();
        self.diagnostics.relay = RelayCheckState::Running {
            job_id: id,
            stopping: false,
        };
        vec![
            Effect::StartJob {
                id,
                request: Request::RelayCheck,
            },
            Effect::Announce(text::DIAG_RELAY_CHECKING.to_owned()),
        ]
    }

    pub fn stop_relay_check(&mut self) -> Vec<Effect> {
        if let RelayCheckState::Running { job_id, stopping } = &mut self.diagnostics.relay
            && !*stopping
        {
            *stopping = true;
            let id = *job_id;
            let mut effects = vec![Effect::StopJob(id)];
            self.cancel_questions_for_job(id, &mut effects);
            return effects;
        }
        Vec::new()
    }

    pub fn toggle_relay_details(&mut self) {
        if let RelayCheckState::Error {
            details_expanded, ..
        } = &mut self.diagnostics.relay
        {
            *details_expanded = !*details_expanded;
        }
    }

    pub fn copy_relay_details(&mut self) -> Vec<Effect> {
        let RelayCheckState::Error { notice, .. } = &self.diagnostics.relay else {
            return Vec::new();
        };
        let details = notice.details.clone();
        self.status_banner = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    pub fn select_diag_peer(&mut self, peer: String) {
        if self.peers.iter().any(|p| p.name == peer) {
            self.diagnostics.selected_peer = Some(peer);
        }
    }

    pub fn set_ping_count(&mut self, count: u64) {
        if self.quitting || matches!(self.diagnostics.ping_run, PingRunState::Running { .. }) {
            return;
        }
        let count = count.clamp(1, 20);
        if self.diagnostics.ping_count != count {
            self.diagnostics.ping_count = count;
            self.diagnostics.ping_run = PingRunState::Idle;
        }
    }

    pub fn set_bench_direction(&mut self, direction: BenchDirection) {
        if self.quitting || matches!(self.diagnostics.bench_run, BenchRunState::Running { .. }) {
            return;
        }
        if self.diagnostics.bench_direction != direction {
            self.diagnostics.bench_direction = direction;
            self.diagnostics.bench_run = BenchRunState::Idle;
        }
    }

    pub fn set_bench_size(&mut self, size: u64) {
        if self.quitting || matches!(self.diagnostics.bench_run, BenchRunState::Running { .. }) {
            return;
        }
        let size = size.clamp(1024 * 1024, 256 * 1024 * 1024);
        if self.diagnostics.bench_size != size {
            self.diagnostics.bench_size = size;
            self.diagnostics.bench_run = BenchRunState::Idle;
        }
    }

    pub fn toggle_ping_server(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        match self.diagnostics.ping_server.clone() {
            DiagServerStatus::Off | DiagServerStatus::Error { .. } => {
                if self.peers.is_empty() {
                    return Vec::new();
                }
                let id = self.alloc_job_id();
                self.diagnostics.ping_server = DiagServerStatus::Starting { job_id: id };
                vec![Effect::StartJob {
                    id,
                    request: Request::PingServe,
                }]
            }
            DiagServerStatus::Starting { job_id }
            | DiagServerStatus::Waiting { job_id }
            | DiagServerStatus::Busy { job_id } => {
                self.diagnostics.ping_server = DiagServerStatus::Stopping { job_id };
                let mut effects = vec![Effect::StopJob(job_id)];
                self.cancel_questions_for_job(job_id, &mut effects);
                effects
            }
            DiagServerStatus::Stopping { .. } => Vec::new(),
        }
    }

    pub fn toggle_ping_server_details(&mut self) {
        if let DiagServerStatus::Error {
            details_expanded, ..
        } = &mut self.diagnostics.ping_server
        {
            *details_expanded = !*details_expanded;
        }
    }

    pub fn copy_ping_server_details(&mut self) -> Vec<Effect> {
        let DiagServerStatus::Error { notice, .. } = &self.diagnostics.ping_server else {
            return Vec::new();
        };
        let details = notice.details.clone();
        self.status_banner = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    /// Remind once per test in this session. Running a client never starts its server.
    pub fn request_diagnostic(&mut self, test: Diagnostic) -> Vec<Effect> {
        let Some(peer) = self.diagnostics.selected_peer.clone() else {
            return Vec::new();
        };
        let Some(target) = self.peers.iter().find(|p| p.name == peer) else {
            return Vec::new();
        };
        if self.quitting || self.modal.is_some() {
            return Vec::new();
        }
        let reminded = match test {
            Diagnostic::Ping => &mut self.diagnostics.ping_reminded,
            Diagnostic::Bench => &mut self.diagnostics.bench_reminded,
        };
        if !*reminded {
            *reminded = true;
            self.modal = Some(Modal::DiagReminder {
                test,
                peer,
                short_key: target.short_key.clone(),
            });
            return Vec::new();
        }
        match test {
            Diagnostic::Ping => self.start_ping(),
            Diagnostic::Bench => self.start_bench(),
        }
    }

    pub fn confirm_diagnostic(&mut self) -> Vec<Effect> {
        let Some(Modal::DiagReminder { test, .. }) = self.modal.as_ref() else {
            return Vec::new();
        };
        let same_target = self.diagnostic_target_is_current();
        let test = *test;
        self.modal = None;
        if same_target {
            self.request_diagnostic(test)
        } else {
            Vec::new()
        }
    }

    pub fn diagnostic_target_is_current(&self) -> bool {
        matches!(&self.modal, Some(Modal::DiagReminder { peer, short_key, .. })
            if self.diagnostics.selected_peer.as_ref() == Some(peer)
                && self.peers.iter().any(|p| p.name == *peer && p.short_key == *short_key))
    }

    pub fn open_diagnostic_results(&mut self, test: Diagnostic) {
        if self.modal.is_none() && !self.quitting {
            self.modal = Some(Modal::DiagResults { test });
        }
    }

    pub fn start_ping(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready
            || self.quitting
            || matches!(self.diagnostics.ping_run, PingRunState::Running { .. })
        {
            return Vec::new();
        }
        let Some(peer) = self.diagnostics.selected_peer.clone() else {
            return Vec::new();
        };
        if !self.peers.iter().any(|p| p.name == peer) {
            return Vec::new();
        }
        let count = self.diagnostics.ping_count;
        let id = self.alloc_job_id();
        self.diagnostics.ping_run = PingRunState::Running {
            job_id: id,
            peer: peer.clone(),
            step: Step::Registering,
            samples: Vec::new(),
            stopping: false,
        };
        vec![Effect::StartJob {
            id,
            request: Request::PingConnect { peer, count },
        }]
    }

    pub fn stop_ping(&mut self) -> Vec<Effect> {
        if let PingRunState::Running {
            job_id, stopping, ..
        } = &mut self.diagnostics.ping_run
            && !*stopping
        {
            *stopping = true;
            let id = *job_id;
            let mut effects = vec![Effect::StopJob(id)];
            self.cancel_questions_for_job(id, &mut effects);
            return effects;
        }
        Vec::new()
    }

    pub fn toggle_ping_run_details(&mut self) {
        if let PingRunState::Error {
            details_expanded, ..
        } = &mut self.diagnostics.ping_run
        {
            *details_expanded = !*details_expanded;
        }
    }

    pub fn copy_ping_run_details(&mut self) -> Vec<Effect> {
        let PingRunState::Error { notice, .. } = &self.diagnostics.ping_run else {
            return Vec::new();
        };
        let details = notice.details.clone();
        self.status_banner = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    pub fn toggle_bench_server(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting {
            return Vec::new();
        }
        match self.diagnostics.bench_server.clone() {
            DiagServerStatus::Off | DiagServerStatus::Error { .. } => {
                if self.peers.is_empty() {
                    return Vec::new();
                }
                let id = self.alloc_job_id();
                self.diagnostics.bench_server = DiagServerStatus::Starting { job_id: id };
                vec![Effect::StartJob {
                    id,
                    request: Request::BenchServe,
                }]
            }
            DiagServerStatus::Starting { job_id }
            | DiagServerStatus::Waiting { job_id }
            | DiagServerStatus::Busy { job_id } => {
                self.diagnostics.bench_server = DiagServerStatus::Stopping { job_id };
                let mut effects = vec![Effect::StopJob(job_id)];
                self.cancel_questions_for_job(job_id, &mut effects);
                effects
            }
            DiagServerStatus::Stopping { .. } => Vec::new(),
        }
    }

    pub fn toggle_bench_server_details(&mut self) {
        if let DiagServerStatus::Error {
            details_expanded, ..
        } = &mut self.diagnostics.bench_server
        {
            *details_expanded = !*details_expanded;
        }
    }

    pub fn copy_bench_server_details(&mut self) -> Vec<Effect> {
        let DiagServerStatus::Error { notice, .. } = &self.diagnostics.bench_server else {
            return Vec::new();
        };
        let details = notice.details.clone();
        self.status_banner = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    pub fn start_bench(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready
            || self.quitting
            || matches!(self.diagnostics.bench_run, BenchRunState::Running { .. })
        {
            return Vec::new();
        }
        let Some(peer) = self.diagnostics.selected_peer.clone() else {
            return Vec::new();
        };
        if !self.peers.iter().any(|p| p.name == peer) {
            return Vec::new();
        }
        let direction = self.diagnostics.bench_direction;
        let size = self.diagnostics.bench_size;
        let id = self.alloc_job_id();
        self.diagnostics.bench_run = BenchRunState::Running {
            job_id: id,
            peer: peer.clone(),
            step: Step::Registering,
            live: None,
            stopping: false,
        };
        vec![Effect::StartJob {
            id,
            request: Request::BenchConnect {
                peer,
                direction,
                size,
            },
        }]
    }

    pub fn stop_bench(&mut self) -> Vec<Effect> {
        if let BenchRunState::Running {
            job_id, stopping, ..
        } = &mut self.diagnostics.bench_run
            && !*stopping
        {
            *stopping = true;
            let id = *job_id;
            let mut effects = vec![Effect::StopJob(id)];
            self.cancel_questions_for_job(id, &mut effects);
            return effects;
        }
        Vec::new()
    }

    pub fn toggle_bench_run_details(&mut self) {
        if let BenchRunState::Error {
            details_expanded, ..
        } = &mut self.diagnostics.bench_run
        {
            *details_expanded = !*details_expanded;
        }
    }

    pub fn copy_bench_run_details(&mut self) -> Vec<Effect> {
        let BenchRunState::Error { notice, .. } = &self.diagnostics.bench_run else {
            return Vec::new();
        };
        let details = notice.details.clone();
        self.status_banner = Some(text::DETAILS_COPIED.to_owned());
        vec![
            Effect::CopyText(details),
            Effect::Announce(text::DETAILS_COPIED.to_owned()),
        ]
    }

    fn on_diagnostic_job_event(&mut self, id: JobId, event: Event) -> Vec<Effect> {
        if let Event::Warning(warning) = event {
            return match warning {
                Warning::AddressTaken { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    let msg = text::takeover_taken(&safe_slot);
                    self.takeover_warning = Some(TakeoverWarning {
                        slot: safe_slot,
                        restored: false,
                    });
                    vec![Effect::Announce(msg)]
                }
                Warning::AddressRestored { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    if let Some(warn) = &mut self.takeover_warning
                        && warn.slot == safe_slot
                    {
                        warn.restored = true;
                        let msg = text::takeover_restored(&warn.slot);
                        return vec![Effect::Announce(msg)];
                    }
                    Vec::new()
                }
                Warning::CodeNotVisible | Warning::CodeVisible | Warning::CodeEnded { .. } => {
                    Vec::new()
                }
            };
        }

        // RelayCheck job
        if matches!(self.diagnostics.relay, RelayCheckState::Running { job_id, .. } if job_id == id)
        {
            let stopping = matches!(
                self.diagnostics.relay,
                RelayCheckState::Running { stopping: true, .. }
            );
            return match event {
                Event::Finished(result) => {
                    let mut effects = Vec::new();
                    self.cancel_questions_for_job(id, &mut effects);
                    match result {
                        Ok(Outcome::RelayChecked(mut res)) => {
                            res.relay = app::safe_text(&res.relay);
                            let msg = text::diag_relay_summary(
                                &res.relay,
                                res.registration_ms,
                                res.custom,
                            );
                            self.diagnostics.relay = RelayCheckState::Done(res);
                            effects.push(Effect::Announce(msg));
                        }
                        Err(Failure {
                            kind: FailureKind::Stopped { .. },
                            ..
                        }) => {
                            self.diagnostics.relay = RelayCheckState::Idle;
                        }
                        Err(failure) => {
                            let notice = describe_failure(&failure);
                            let msg = notice.message.clone();
                            self.diagnostics.relay = RelayCheckState::Error {
                                notice,
                                details_expanded: false,
                            };
                            effects.push(Effect::Announce(msg));
                        }
                        Ok(_) => {
                            self.diagnostics.relay = RelayCheckState::Idle;
                        }
                    }
                    self.maybe_close_after_job_finished(&mut effects);
                    effects
                }
                other if stopping => {
                    cancel_event_question(other);
                    Vec::new()
                }
                Event::Ask(Question::Passphrase {
                    wrong_before,
                    reply,
                }) => self.enqueue_job_passphrase(id, wrong_before, reply),
                other => {
                    cancel_event_question(other);
                    Vec::new()
                }
            };
        }

        // PingServe job
        if self.diagnostics.ping_server.job_id() == Some(id) {
            let stopping = self.diagnostics.ping_server.is_stopping();
            return match event {
                Event::Finished(result) => {
                    let mut effects = Vec::new();
                    self.cancel_questions_for_job(id, &mut effects);
                    match result {
                        Ok(_)
                        | Err(Failure {
                            kind: FailureKind::Stopped { .. },
                            ..
                        }) => {
                            self.diagnostics.ping_server = DiagServerStatus::Off;
                        }
                        Err(failure) => {
                            let notice = describe_failure(&failure);
                            let msg = notice.message.clone();
                            self.diagnostics.ping_server = DiagServerStatus::Error {
                                notice,
                                details_expanded: false,
                            };
                            effects.push(Effect::Announce(msg));
                        }
                    }
                    self.maybe_close_after_job_finished(&mut effects);
                    effects
                }
                other if stopping => {
                    cancel_event_question(other);
                    Vec::new()
                }
                Event::Step(Step::WaitingForPeer) => {
                    self.diagnostics.ping_server = DiagServerStatus::Waiting { job_id: id };
                    vec![Effect::Announce(text::DIAG_PING_SERVE_WAITING.to_owned())]
                }
                Event::Ask(Question::Passphrase {
                    wrong_before,
                    reply,
                }) => self.enqueue_job_passphrase(id, wrong_before, reply),
                other => {
                    cancel_event_question(other);
                    Vec::new()
                }
            };
        }

        // PingConnect job
        if matches!(self.diagnostics.ping_run, PingRunState::Running { job_id, .. } if job_id == id)
        {
            let stopping = matches!(
                self.diagnostics.ping_run,
                PingRunState::Running { stopping: true, .. }
            );
            return match event {
                Event::Finished(result) => {
                    let mut effects = Vec::new();
                    self.cancel_questions_for_job(id, &mut effects);
                    if self.invalidated_peer_jobs.remove(&id) {
                        self.diagnostics.ping_run = PingRunState::Idle;
                        self.maybe_close_after_job_finished(&mut effects);
                        return effects;
                    }
                    let peer = match &self.diagnostics.ping_run {
                        PingRunState::Running { peer, .. } => peer.clone(),
                        _ => String::new(),
                    };
                    match result {
                        Ok(Outcome::PingDone { peer, mut samples }) => {
                            let safe_peer = app::safe_text(&peer);
                            for sample in &mut samples {
                                sample.route = app::safe_text(&sample.route);
                                sample.carrier = app::safe_text(&sample.carrier);
                            }
                            if let Some(summary) = format_ping_summary(&safe_peer, &samples) {
                                effects.push(Effect::Announce(summary));
                            }
                            self.diagnostics.ping_run = PingRunState::Done {
                                peer: safe_peer,
                                samples,
                            };
                        }
                        Err(Failure {
                            kind: FailureKind::Stopped { .. },
                            ..
                        }) => {
                            let prev_samples = match &self.diagnostics.ping_run {
                                PingRunState::Running { samples, .. } => samples.clone(),
                                _ => Vec::new(),
                            };
                            if prev_samples.is_empty() {
                                self.diagnostics.ping_run = PingRunState::Idle;
                            } else {
                                self.diagnostics.ping_run = PingRunState::Done {
                                    peer,
                                    samples: prev_samples,
                                };
                            }
                        }
                        Err(failure) => {
                            let notice = describe_failure(&failure);
                            let msg = notice.message.clone();
                            self.diagnostics.ping_run = PingRunState::Error {
                                peer,
                                notice,
                                details_expanded: false,
                            };
                            effects.push(Effect::Announce(msg));
                        }
                        Ok(_) => {
                            self.diagnostics.ping_run = PingRunState::Idle;
                        }
                    }
                    self.maybe_close_after_job_finished(&mut effects);
                    effects
                }
                other if stopping => {
                    cancel_event_question(other);
                    Vec::new()
                }
                Event::Step(step) => {
                    if let PingRunState::Running { step: slot, .. } = &mut self.diagnostics.ping_run
                    {
                        *slot = step;
                    }
                    Vec::new()
                }
                Event::Diagnostic(DiagnosticEvent::PingSample(mut sample)) => {
                    if let PingRunState::Running { samples, .. } = &mut self.diagnostics.ping_run {
                        sample.route = app::safe_text(&sample.route);
                        sample.carrier = app::safe_text(&sample.carrier);
                        samples.push(sample);
                    }
                    Vec::new()
                }
                Event::Ask(Question::Passphrase {
                    wrong_before,
                    reply,
                }) => self.enqueue_job_passphrase(id, wrong_before, reply),
                other => {
                    cancel_event_question(other);
                    Vec::new()
                }
            };
        }

        // BenchServe job
        if self.diagnostics.bench_server.job_id() == Some(id) {
            let stopping = self.diagnostics.bench_server.is_stopping();
            return match event {
                Event::Finished(result) => {
                    let mut effects = Vec::new();
                    self.cancel_questions_for_job(id, &mut effects);
                    match result {
                        Ok(_)
                        | Err(Failure {
                            kind: FailureKind::Stopped { .. },
                            ..
                        }) => {
                            self.diagnostics.bench_server = DiagServerStatus::Off;
                        }
                        Err(failure) => {
                            let notice = describe_failure(&failure);
                            let msg = notice.message.clone();
                            self.diagnostics.bench_server = DiagServerStatus::Error {
                                notice,
                                details_expanded: false,
                            };
                            effects.push(Effect::Announce(msg));
                        }
                    }
                    self.maybe_close_after_job_finished(&mut effects);
                    effects
                }
                other if stopping => {
                    cancel_event_question(other);
                    Vec::new()
                }
                Event::Step(Step::WaitingForPeer) => {
                    self.diagnostics.bench_server = DiagServerStatus::Waiting { job_id: id };
                    vec![Effect::Announce(text::DIAG_BENCH_SERVE_WAITING.to_owned())]
                }
                Event::Step(Step::Transferring) => {
                    self.diagnostics.bench_server = DiagServerStatus::Busy { job_id: id };
                    Vec::new()
                }
                Event::Ask(Question::Passphrase {
                    wrong_before,
                    reply,
                }) => self.enqueue_job_passphrase(id, wrong_before, reply),
                other => {
                    cancel_event_question(other);
                    Vec::new()
                }
            };
        }

        // BenchConnect job
        if matches!(self.diagnostics.bench_run, BenchRunState::Running { job_id, .. } if job_id == id)
        {
            let stopping = matches!(
                self.diagnostics.bench_run,
                BenchRunState::Running { stopping: true, .. }
            );
            return match event {
                Event::Finished(result) => {
                    let mut effects = Vec::new();
                    self.cancel_questions_for_job(id, &mut effects);
                    if self.invalidated_peer_jobs.remove(&id) {
                        self.diagnostics.bench_run = BenchRunState::Idle;
                        self.maybe_close_after_job_finished(&mut effects);
                        return effects;
                    }
                    let peer = match &self.diagnostics.bench_run {
                        BenchRunState::Running { peer, .. } => peer.clone(),
                        _ => String::new(),
                    };
                    match result {
                        Ok(Outcome::BenchDone { peer, mut results }) => {
                            let safe_peer = app::safe_text(&peer);
                            for result in &mut results {
                                result.route = app::safe_text(&result.route);
                                result.carrier = app::safe_text(&result.carrier);
                            }
                            if let Some(first) = results.first() {
                                let dir = bench_direction_label(first.direction);
                                let line = text::diag_bench_result_line(
                                    dir,
                                    first.mbps,
                                    &app::format_size(first.bytes),
                                    first.seconds,
                                    &first.route,
                                    &first.carrier,
                                );
                                effects.push(Effect::Announce(line));
                            }
                            self.diagnostics.bench_run = BenchRunState::Done {
                                peer: safe_peer,
                                results,
                            };
                        }
                        Err(Failure {
                            kind: FailureKind::Stopped { .. },
                            ..
                        }) => {
                            self.diagnostics.bench_run = BenchRunState::Idle;
                        }
                        Err(failure) => {
                            let notice = describe_failure(&failure);
                            let msg = notice.message.clone();
                            self.diagnostics.bench_run = BenchRunState::Error {
                                peer,
                                notice,
                                details_expanded: false,
                            };
                            effects.push(Effect::Announce(msg));
                        }
                        Ok(_) => {
                            self.diagnostics.bench_run = BenchRunState::Idle;
                        }
                    }
                    self.maybe_close_after_job_finished(&mut effects);
                    effects
                }
                other if stopping => {
                    cancel_event_question(other);
                    Vec::new()
                }
                Event::Step(step) => {
                    if let BenchRunState::Running { step: slot, .. } =
                        &mut self.diagnostics.bench_run
                    {
                        *slot = step;
                    }
                    Vec::new()
                }
                Event::Diagnostic(DiagnosticEvent::BenchPhase {
                    direction,
                    done,
                    total,
                    mbps,
                    route,
                }) => {
                    if let BenchRunState::Running { live, .. } = &mut self.diagnostics.bench_run {
                        *live = Some(BenchLivePhase {
                            direction,
                            done,
                            total,
                            mbps,
                            route: app::safe_text(&route),
                        });
                    }
                    Vec::new()
                }
                Event::Ask(Question::Passphrase {
                    wrong_before,
                    reply,
                }) => self.enqueue_job_passphrase(id, wrong_before, reply),
                other => {
                    cancel_event_question(other);
                    Vec::new()
                }
            };
        }

        cancel_event_question(event);
        Vec::new()
    }

    fn enqueue_job_passphrase(
        &mut self,
        job_id: JobId,
        wrong_before: bool,
        reply: Reply<Secret>,
    ) -> Vec<Effect> {
        let was_empty = self.questions.is_empty();
        self.questions.push_back(PendingQuestion::Passphrase {
            generation: None,
            job_id: Some(job_id),
            wrong_before,
            reply: Some(reply),
        });
        if was_empty {
            let announcement = if wrong_before {
                text::PASSPHRASE_WRONG
            } else {
                text::PASSPHRASE_PROMPT_ANNOUNCEMENT
            };
            vec![
                Effect::ClearPassphraseInput,
                Effect::Focus("passphrase-input".into()),
                Effect::Announce(announcement.to_owned()),
            ]
        } else {
            Vec::new()
        }
    }

    fn maybe_close_after_job_finished(&mut self, effects: &mut Vec<Effect>) {
        if self.quitting && !self.has_any_live_job() {
            self.quit_deadline = None;
            effects.push(Effect::CloseWindow);
        }
    }

    // -------------------------------------------------------------------------
    // Chat tab actions and job events
    // -------------------------------------------------------------------------

    pub fn select_chat_peer(&mut self, peer: String) {
        if self.peers.iter().any(|p| p.name == peer) {
            if self.chat.selected_peer.as_ref() != Some(&peer)
                && matches!(self.chat.session, ChatSessionState::Error { .. })
            {
                self.chat.session = ChatSessionState::Idle;
                self.chat.last_start = None;
            }
            self.chat.selected_peer = Some(peer);
        }
    }

    pub fn open_chat_join(&mut self) {
        if matches!(
            self.chat.session,
            ChatSessionState::Error { .. } | ChatSessionState::Ended { .. }
        ) {
            self.chat.session = ChatSessionState::Idle;
            self.chat.last_start = None;
        }
        self.chat.joining = true;
        self.chat.code_error = None;
    }

    pub fn open_chat_from_peer(&mut self, peer: String) {
        if self.quitting || !self.peers.iter().any(|p| p.name == peer) {
            return;
        }
        self.select_tab(MainTab::Chat);
        if !self.chat.has_live_job() {
            self.open_chat_join();
            self.select_chat_peer(peer);
        }
    }

    pub fn clear_chat_code_error(&mut self) {
        self.chat.code_error = None;
    }

    pub fn start_chat_serve_code(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || self.chat.has_live_job() {
            return Vec::new();
        }
        if self
            .machine
            .as_ref()
            .is_some_and(|m| m.relay == RelayInfo::DirectOnly)
        {
            return Vec::new();
        }
        self.chat.code_error = None;
        let id = self.alloc_job_id();
        self.chat.last_start = Some(ChatStartMode::ServeCode);
        self.chat.typed_code = None;
        self.chat.session = ChatSessionState::Starting {
            job_id: id,
            mode: ChatStartMode::ServeCode,
            step: Step::Registering,
            code: None,
            code_expires_clock: None,
            code_not_visible: false,
            info_note: None,
            stopping: false,
        };
        vec![
            Effect::ClearChatDraft,
            Effect::StartJob {
                id,
                request: Request::ChatServe { peers_only: false },
            },
        ]
    }

    pub fn start_chat_serve_peers_only(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready
            || self.quitting
            || self.chat.has_live_job()
            || self.peers.is_empty()
        {
            return Vec::new();
        }
        self.chat.code_error = None;
        let id = self.alloc_job_id();
        self.chat.last_start = Some(ChatStartMode::ServePeersOnly);
        self.chat.typed_code = None;
        self.chat.session = ChatSessionState::Starting {
            job_id: id,
            mode: ChatStartMode::ServePeersOnly,
            step: Step::Registering,
            code: None,
            code_expires_clock: None,
            code_not_visible: false,
            info_note: None,
            stopping: false,
        };
        vec![
            Effect::ClearChatDraft,
            Effect::StartJob {
                id,
                request: Request::ChatServe { peers_only: true },
            },
        ]
    }

    pub fn start_chat_connect_code(&mut self, raw_code: &str) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || self.chat.has_live_job() {
            return Vec::new();
        }
        if self
            .machine
            .as_ref()
            .is_some_and(|m| m.relay == RelayInfo::DirectOnly)
        {
            return Vec::new();
        }
        let code = match Code::parse(raw_code) {
            Ok(code) => code,
            Err(_) => {
                self.chat.code_error = Some(text::CODE_INVALID_ERROR.to_owned());
                return vec![Effect::Announce(text::CODE_INVALID_ERROR.to_owned())];
            }
        };
        self.chat.code_error = None;
        let id = self.alloc_job_id();
        self.chat.last_start = Some(ChatStartMode::ConnectCode);
        self.chat.joining = true;
        self.chat.typed_code = Some(code.clone());
        self.chat.session = ChatSessionState::Starting {
            job_id: id,
            mode: ChatStartMode::ConnectCode,
            step: Step::Registering,
            code: None,
            code_expires_clock: None,
            code_not_visible: false,
            info_note: None,
            stopping: false,
        };
        vec![
            Effect::ClearChatCodeInput,
            Effect::ClearChatDraft,
            Effect::StartJob {
                id,
                request: Request::ChatConnectCode { code },
            },
        ]
    }

    pub fn start_chat_connect_peer(&mut self) -> Vec<Effect> {
        if self.load != LoadState::Ready || self.quitting || self.chat.has_live_job() {
            return Vec::new();
        }
        let Some(peer) = self.chat.selected_peer.clone() else {
            return Vec::new();
        };
        if !self.peers.iter().any(|p| p.name == peer) {
            return Vec::new();
        }
        self.chat.code_error = None;
        let id = self.alloc_job_id();
        self.chat.last_start = Some(ChatStartMode::ConnectPeer { peer: peer.clone() });
        self.chat.typed_code = None;
        self.chat.session = ChatSessionState::Starting {
            job_id: id,
            mode: ChatStartMode::ConnectPeer { peer: peer.clone() },
            step: Step::Registering,
            code: None,
            code_expires_clock: None,
            code_not_visible: false,
            info_note: None,
            stopping: false,
        };
        vec![
            Effect::ClearChatCodeInput,
            Effect::ClearChatDraft,
            Effect::StartJob {
                id,
                request: Request::ChatConnectPeer { peer },
            },
        ]
    }

    /// Starts the last failed chat again in the same way.
    pub fn retry_chat(&mut self) -> Vec<Effect> {
        if !self.chat.can_retry() {
            return Vec::new();
        }
        match self.chat.last_start.clone() {
            Some(ChatStartMode::ServeCode) => self.start_chat_serve_code(),
            Some(ChatStartMode::ServePeersOnly) => self.start_chat_serve_peers_only(),
            Some(ChatStartMode::ConnectPeer { peer })
                if self.peers.iter().any(|p| p.name == peer) =>
            {
                self.chat.selected_peer = Some(peer);
                self.start_chat_connect_peer()
            }
            _ => Vec::new(),
        }
    }

    pub fn copy_chat_code(&mut self) -> Vec<Effect> {
        if let ChatSessionState::Starting {
            code: Some(code),
            info_note,
            ..
        } = &mut self.chat.session
        {
            *info_note = Some(text::CODE_COPIED_NOTE.to_owned());
            return vec![
                Effect::CopySecret(code.clone()),
                Effect::Announce(text::CODE_COPIED_NOTE.to_owned()),
            ];
        }
        Vec::new()
    }

    pub fn stop_or_leave_chat(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        match &mut self.chat.session {
            ChatSessionState::Starting {
                job_id,
                code,
                code_expires_clock,
                code_not_visible,
                stopping,
                ..
            } if !*stopping => {
                let id = *job_id;
                *code = None;
                *code_expires_clock = None;
                *code_not_visible = false;
                *stopping = true;
                effects.push(Effect::StopJob(id));
                self.forget_own_number(id);
                self.cancel_questions_for_job(id, &mut effects);
            }
            ChatSessionState::Active {
                job_id, stopping, ..
            } if !*stopping => {
                let id = *job_id;
                *stopping = true;
                effects.push(Effect::SendChat {
                    id,
                    command: ChatCommand::Quit,
                });
                self.cancel_questions_for_job(id, &mut effects);
            }
            _ => {}
        }
        effects
    }

    pub fn open_leave_chat(&mut self) {
        if let ChatSessionState::Active {
            job_id,
            stopping: false,
            ..
        } = self.chat.session
            && self.modal.is_none()
            && !self.quitting
        {
            self.modal = Some(Modal::LeaveChat { id: job_id });
        }
    }

    pub fn confirm_leave_chat(&mut self) -> Vec<Effect> {
        let Some(Modal::LeaveChat { id }) = self.modal else {
            return Vec::new();
        };
        self.modal = None;
        if self.chat.job_id() != Some(id) {
            return self.reset_chat();
        }
        self.chat.leaving = true;
        self.stop_or_leave_chat()
    }

    pub fn reset_chat(&mut self) -> Vec<Effect> {
        if matches!(
            self.chat.session,
            ChatSessionState::Ended { .. } | ChatSessionState::Error { .. }
        ) {
            self.chat.session = ChatSessionState::Idle;
            self.chat.joining = false;
            self.chat.code_error = None;
            self.chat.last_start = None;
            return vec![Effect::ClearChatCodeInput, Effect::ClearChatDraft];
        }
        Vec::new()
    }

    pub fn send_chat_message(&mut self, raw_text: String) -> Vec<Effect> {
        if self.quitting || raw_text.trim().is_empty() {
            return Vec::new();
        }
        let ChatSessionState::Active {
            job_id,
            stopping: false,
            notice,
            ..
        } = &mut self.chat.session
        else {
            return Vec::new();
        };
        if raw_text.len() > app::CHAT_TEXT_LIMIT {
            let message = text::chat_too_long(app::CHAT_TEXT_LIMIT / 1024);
            *notice = Some(message.clone());
            return vec![Effect::Announce(message)];
        }
        *notice = None;
        let id = *job_id;
        // The host skips what follows a message it could not send, so the draft is kept.
        vec![
            Effect::SendChat {
                id,
                command: ChatCommand::SendText(raw_text),
            },
            Effect::ClearChatDraft,
        ]
    }

    /// Reports a message the session no longer accepts; its text stays in the composer.
    pub fn on_chat_send_failed(&mut self) -> Vec<Effect> {
        if let ChatSessionState::Active { notice, .. } = &mut self.chat.session {
            *notice = Some(text::CHAT_SEND_FAILED.to_owned());
        }
        vec![Effect::Announce(text::CHAT_SEND_FAILED.to_owned())]
    }

    pub fn request_chat_attach_file(&self) -> Vec<Effect> {
        if self.quitting || self.chat.has_pending_outgoing_offer() {
            return Vec::new();
        }
        if let ChatSessionState::Active {
            job_id,
            reconnecting: false,
            stopping: false,
            ..
        } = &self.chat.session
        {
            return vec![Effect::OpenFileDialog {
                purpose: FilePurpose::ChatOffer(*job_id),
            }];
        }
        Vec::new()
    }

    pub fn request_chat_attach_folder(&self) -> Vec<Effect> {
        if self.quitting || self.chat.has_pending_outgoing_offer() {
            return Vec::new();
        }
        if let ChatSessionState::Active {
            job_id,
            reconnecting: false,
            stopping: false,
            ..
        } = &self.chat.session
        {
            return vec![Effect::OpenFolderDialog {
                purpose: FolderPurpose::ChatOffer(*job_id),
                directory: None,
            }];
        }
        Vec::new()
    }

    fn send_chat_offer(&mut self, path: PathBuf) -> Vec<Effect> {
        if self.quitting || self.chat.has_pending_outgoing_offer() {
            return Vec::new();
        }
        let ChatSessionState::Active {
            job_id,
            reconnecting: false,
            stopping: false,
            notice,
            ..
        } = &mut self.chat.session
        else {
            return Vec::new();
        };
        *notice = None;
        vec![Effect::SendChat {
            id: *job_id,
            command: ChatCommand::SendOffer(path),
        }]
    }

    pub fn cancel_chat_outgoing_offer(&mut self) -> Vec<Effect> {
        if let ChatSessionState::Active {
            job_id,
            stopping: false,
            ..
        } = &self.chat.session
        {
            return vec![Effect::SendChat {
                id: *job_id,
                command: ChatCommand::CancelOffer,
            }];
        }
        Vec::new()
    }

    pub fn request_accept_chat_offer(&self, offer_id: u64) -> Vec<Effect> {
        if self.quitting {
            return Vec::new();
        }
        let job_id = match &self.chat.session {
            ChatSessionState::Active {
                job_id,
                stopping: false,
                items,
                ..
            } if items.iter().any(|item| {
                matches!(
                    item,
                    ChatTimelineItem::Offer(o)
                        if !o.outgoing && o.id == offer_id && matches!(o.status, ChatOfferStatus::Pending)
                )
            }) =>
            {
                *job_id
            }
            _ => return Vec::new(),
        };
        vec![Effect::OpenFolderDialog {
            purpose: FolderPurpose::ChatAcceptOffer { job_id, offer_id },
            directory: settings::initial_destination(&self.settings),
        }]
    }

    fn accept_chat_offer(&mut self, offer_id: u64, folder: PathBuf) -> Vec<Effect> {
        if let ChatSessionState::Active {
            job_id,
            stopping: false,
            notice,
            ..
        } = &mut self.chat.session
        {
            *notice = None;
            return vec![Effect::SendChat {
                id: *job_id,
                command: ChatCommand::AcceptOffer {
                    id: offer_id,
                    folder,
                },
            }];
        }
        Vec::new()
    }

    pub fn reject_chat_offer(&mut self, offer_id: u64) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let ChatSessionState::Active {
            job_id,
            stopping: false,
            ..
        } = &self.chat.session
        {
            let id = *job_id;
            effects.push(Effect::SendChat {
                id,
                command: ChatCommand::RejectOffer { id: offer_id },
            });
            self.cancel_replace_questions_for_job(id, &mut effects);
        }
        effects
    }

    pub fn reveal_chat_offer(&self, offer_id: u64) -> Vec<Effect> {
        let items = match &self.chat.session {
            ChatSessionState::Active { items, .. } | ChatSessionState::Ended { items, .. } => items,
            _ => return Vec::new(),
        };
        for item in items {
            if let ChatTimelineItem::Offer(offer) = item
                && !offer.outgoing
                && offer.id == offer_id
                && let ChatOfferStatus::Completed {
                    path: Some(path), ..
                } = &offer.status
            {
                return vec![Effect::RevealPath(path.clone())];
            }
        }
        Vec::new()
    }

    pub fn dismiss_chat_notice(&mut self) {
        if let ChatSessionState::Active { notice, .. } = &mut self.chat.session {
            *notice = None;
        }
    }

    pub fn toggle_chat_error_details(&mut self) {
        if let ChatSessionState::Error {
            details_expanded, ..
        } = &mut self.chat.session
        {
            *details_expanded = !*details_expanded;
        }
    }

    pub fn copy_chat_error_details(&mut self) -> Vec<Effect> {
        if let ChatSessionState::Error {
            notice, info_note, ..
        } = &mut self.chat.session
        {
            *info_note = Some(text::DETAILS_COPIED.to_owned());
            return vec![
                Effect::CopyText(notice.details.clone()),
                Effect::Announce(text::DETAILS_COPIED.to_owned()),
            ];
        }
        Vec::new()
    }

    fn on_chat_job_event(&mut self, id: JobId, event: Event, now: f64) -> Vec<Effect> {
        let is_stopping = matches!(
            self.chat.session,
            ChatSessionState::Starting { stopping: true, .. }
                | ChatSessionState::Active { stopping: true, .. }
        );
        if matches!(event, Event::Step(_) | Event::Ask(_) | Event::Finished(_)) {
            self.forget_own_number(id);
        }

        match event {
            Event::Finished(result) => {
                let typed_code = self.chat.typed_code.take();
                let mut effects = Vec::new();
                self.cancel_questions_for_job(id, &mut effects);
                let prev = std::mem::take(&mut self.chat.session);
                if std::mem::take(&mut self.chat.leaving) {
                    self.chat.joining = false;
                    self.chat.last_start = None;
                    effects.extend([
                        Effect::ClearChatCodeInput,
                        Effect::ClearChatDraft,
                        Effect::Announce(text::CHAT_ENDED_BY_YOU.to_owned()),
                    ]);
                    self.maybe_close_after_job_finished(&mut effects);
                    return effects;
                }
                match (prev, result) {
                    (
                        ChatSessionState::Active {
                            admission,
                            mut items,
                            ..
                        },
                        Ok(Outcome::ChatEnded {
                            peer_left,
                            undelivered,
                        }),
                    ) => {
                        cancel_active_chat_offers(&mut items);
                        let sender = chat_sender_label(&admission);
                        let reason = if peer_left {
                            text::chat_peer_left_notice(sender)
                        } else {
                            text::CHAT_ENDED_BY_YOU.to_owned()
                        };
                        if !peer_left {
                            items.push(ChatTimelineItem::System(reason.clone()));
                        }
                        if undelivered > 0 {
                            items.push(ChatTimelineItem::System(text::chat_undelivered_warning(
                                undelivered,
                            )));
                        }
                        self.chat.session = ChatSessionState::Ended {
                            admission: Some(admission),
                            items,
                            reason: reason.clone(),
                            undelivered,
                        };
                        effects.push(Effect::Announce(reason));
                    }
                    (
                        ChatSessionState::Active {
                            admission,
                            mut items,
                            ..
                        },
                        Err(Failure {
                            kind: FailureKind::Stopped { .. },
                            ..
                        }),
                    ) => {
                        cancel_active_chat_offers(&mut items);
                        let undelivered = count_unacked_messages(&items);
                        let reason = text::CHAT_ENDED_BY_YOU.to_owned();
                        items.push(ChatTimelineItem::System(reason.clone()));
                        if undelivered > 0 {
                            items.push(ChatTimelineItem::System(text::chat_undelivered_warning(
                                undelivered,
                            )));
                        }
                        self.chat.session = ChatSessionState::Ended {
                            admission: Some(admission),
                            items,
                            reason,
                            undelivered,
                        };
                    }
                    (
                        ChatSessionState::Active {
                            admission,
                            mut items,
                            ..
                        },
                        Err(failure),
                    ) => {
                        cancel_active_chat_offers(&mut items);
                        let undelivered = count_unacked_messages(&items);
                        let notice = describe_failure(&failure);
                        let msg = notice.message.clone();
                        items.push(ChatTimelineItem::System(msg.clone()));
                        if undelivered > 0 {
                            items.push(ChatTimelineItem::System(text::chat_undelivered_warning(
                                undelivered,
                            )));
                        }
                        self.chat.session = ChatSessionState::Ended {
                            admission: Some(admission),
                            items,
                            reason: msg.clone(),
                            undelivered,
                        };
                        effects.push(Effect::Announce(msg));
                    }
                    (
                        _,
                        Ok(_)
                        | Err(Failure {
                            kind: FailureKind::Stopped { .. },
                            ..
                        }),
                    ) => {
                        self.chat.session = ChatSessionState::Idle;
                    }
                    (_, Err(failure)) => {
                        // The message asks to check the words: show them again.
                        if let Some(code) = typed_code
                            && failure.kind == FailureKind::NoAnswer
                            && self.chat.joining
                            && self.chat_visible()
                        {
                            effects.push(Effect::SetChatCodeInput(code));
                        }
                        let notice = describe_failure(&failure);
                        let msg = notice.message.clone();
                        self.chat.session = ChatSessionState::Error {
                            notice,
                            details_expanded: false,
                            info_note: None,
                        };
                        effects.push(Effect::Announce(msg));
                    }
                }
                self.maybe_close_after_job_finished(&mut effects);
                effects
            }
            other if is_stopping => {
                cancel_event_question(other);
                Vec::new()
            }
            Event::Warning(warning) => match warning {
                Warning::AddressTaken { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    let msg = text::takeover_taken(&safe_slot);
                    self.takeover_warning = Some(TakeoverWarning {
                        slot: safe_slot,
                        restored: false,
                    });
                    vec![Effect::Announce(msg)]
                }
                Warning::AddressRestored { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    if let Some(warn) = &mut self.takeover_warning
                        && warn.slot == safe_slot
                    {
                        warn.restored = true;
                        let msg = text::takeover_restored(&warn.slot);
                        return vec![Effect::Announce(msg)];
                    }
                    Vec::new()
                }
                Warning::CodeNotVisible => {
                    if let ChatSessionState::Starting {
                        code_not_visible, ..
                    } = &mut self.chat.session
                    {
                        *code_not_visible = true;
                        return vec![Effect::Announce(text::CODE_NOT_VISIBLE_WARNING.to_owned())];
                    }
                    Vec::new()
                }
                Warning::CodeVisible => {
                    if let ChatSessionState::Starting {
                        code_not_visible, ..
                    } = &mut self.chat.session
                    {
                        *code_not_visible = false;
                    }
                    Vec::new()
                }
                Warning::CodeEnded { expired } => {
                    let mut effects = Vec::new();
                    // The number of whoever used the code no longer matters.
                    self.forget_own_number(id);
                    self.cancel_number_questions_for_job(id, &mut effects);
                    if let ChatSessionState::Starting {
                        mode,
                        step,
                        code,
                        code_expires_clock,
                        code_not_visible,
                        info_note,
                        ..
                    } = &mut self.chat.session
                    {
                        let message = if expired {
                            text::CHAT_CODE_EXPIRED_NOTE
                        } else {
                            text::CHAT_CODE_FAILED_NOTE
                        };
                        *mode = ChatStartMode::ServePeersOnly;
                        *step = Step::WaitingForPeer;
                        *code = None;
                        *code_expires_clock = None;
                        *code_not_visible = false;
                        *info_note = Some(message.to_owned());
                        effects.push(Effect::Announce(message.to_owned()));
                    }
                    effects
                }
            },
            Event::Step(step) => {
                if let ChatSessionState::Starting { step: slot, .. } = &mut self.chat.session {
                    *slot = step;
                }
                Vec::new()
            }
            Event::Code(code) => {
                if let ChatSessionState::Starting {
                    code: slot,
                    code_expires_clock,
                    ..
                } = &mut self.chat.session
                {
                    *slot = Some(code);
                    *code_expires_clock = Some(now + CODE_TIMEOUT_SECS);
                    self.last_countdown_tick = Some(now.max(0.0).floor() as u64);
                    let mut effects = vec![
                        Effect::ScheduleCountdownTick,
                        Effect::Announce(text::CODE_READY_ANNOUNCEMENT.to_owned()),
                    ];
                    if self.chat_visible() {
                        effects.push(Effect::ScrollTo("chat-starting".into()));
                    }
                    return effects;
                }
                Vec::new()
            }
            Event::Chat(chat_event) => self.on_chat_event(id, chat_event),
            Event::Ask(question) => match question {
                Question::Passphrase {
                    wrong_before,
                    reply,
                } => self.enqueue_job_passphrase(id, wrong_before, reply),
                Question::Number {
                    mine,
                    attempts_left,
                    reply,
                } => {
                    let was_empty = self.questions.is_empty();
                    self.questions.push_back(PendingQuestion::Number {
                        job_id: id,
                        operation: text::CHAT_OP_LABEL.to_owned(),
                        mine: app::safe_text(&mine),
                        attempts_left,
                        reply: Some(reply),
                    });
                    if was_empty {
                        vec![
                            Effect::ClearNumberInput,
                            Effect::Focus("number-input".into()),
                            Effect::Announce(text::NUMBER_PROMPT_ANNOUNCEMENT.to_owned()),
                        ]
                    } else {
                        Vec::new()
                    }
                }
                Question::Replace {
                    folder,
                    replaced,
                    merged,
                    reply,
                } => {
                    let was_empty = self.questions.is_empty();
                    self.questions.push_back(PendingQuestion::Replace {
                        job_id: id,
                        operation: text::CHAT_OP_LABEL.to_owned(),
                        folder: app::safe_text(&folder.display().to_string()),
                        replaced: replaced
                            .into_iter()
                            .map(|p| app::safe_text(&p.display().to_string()))
                            .collect(),
                        merged: merged
                            .into_iter()
                            .map(|p| app::safe_text(&p.display().to_string()))
                            .collect(),
                        reply: Some(reply),
                    });
                    if was_empty {
                        vec![
                            Effect::Focus("replace-cancel".into()),
                            Effect::Announce(text::REPLACE_PROMPT_ANNOUNCEMENT.to_owned()),
                        ]
                    } else {
                        Vec::new()
                    }
                }
                Question::PeerName { reply, .. } => {
                    reply.cancel();
                    Vec::new()
                }
            },
            Event::Progress { .. } | Event::Incoming(_) | Event::Diagnostic(_) => Vec::new(),
        }
    }

    fn on_chat_event(&mut self, job_id: JobId, event: ChatEvent) -> Vec<Effect> {
        match event {
            ChatEvent::Ready { admission } => {
                let safe_admission = match admission {
                    ChatAdmission::Code => ChatAdmission::Code,
                    ChatAdmission::PairedMachine { peer } => ChatAdmission::PairedMachine {
                        peer: app::safe_text(&peer),
                    },
                };
                let mut effects = Vec::new();
                self.forget_own_number(job_id);
                self.chat.typed_code = None;
                if !self.chat_visible() {
                    self.chat.unread += 1;
                }
                self.cancel_number_questions_for_job(job_id, &mut effects);
                let label = match &safe_admission {
                    ChatAdmission::Code => text::CHAT_ADMISSION_CODE.to_owned(),
                    ChatAdmission::PairedMachine { peer } => text::chat_admission_peer(peer),
                };
                self.chat.session = ChatSessionState::Active {
                    job_id,
                    admission: safe_admission,
                    reconnecting: false,
                    items: Vec::new(),
                    notice: None,
                    stopping: false,
                };
                effects.push(Effect::Focus("chat-composer".into()));
                effects.push(Effect::Announce(label));
                effects
            }
            ChatEvent::Reconnecting => {
                let mut effects = Vec::new();
                self.cancel_replace_questions_for_job(job_id, &mut effects);
                if let ChatSessionState::Active {
                    reconnecting,
                    items,
                    ..
                } = &mut self.chat.session
                {
                    *reconnecting = true;
                    items.push(ChatTimelineItem::System(text::CHAT_RECONNECTING.to_owned()));
                    effects.push(Effect::Announce(text::CHAT_RECONNECTING.to_owned()));
                }
                effects
            }
            ChatEvent::Reconnected { resent } => {
                if let ChatSessionState::Active {
                    reconnecting,
                    items,
                    ..
                } = &mut self.chat.session
                {
                    *reconnecting = false;
                    let msg = text::chat_reconnected_notice(resent);
                    items.push(ChatTimelineItem::System(msg.clone()));
                    return vec![Effect::Announce(msg)];
                }
                Vec::new()
            }
            ChatEvent::Message {
                seq,
                text: body,
                incoming,
            } => {
                let away = !self.chat_visible();
                if let ChatSessionState::Active {
                    admission, items, ..
                } = &mut self.chat.session
                {
                    items.push(ChatTimelineItem::Message {
                        seq,
                        text: app::safe_multiline(&body),
                        incoming,
                        acked: incoming,
                    });
                    // On the Chat tab, the transcript is a live log that reads new messages.
                    if incoming && away {
                        self.chat.unread += 1;
                        let message = text::chat_new_message(chat_sender_label(admission));
                        return vec![Effect::Announce(message)];
                    }
                }
                Vec::new()
            }
            ChatEvent::MessageAcked { seq } => {
                if let ChatSessionState::Active { items, .. } = &mut self.chat.session {
                    for item in items.iter_mut() {
                        if let ChatTimelineItem::Message {
                            seq: msg_seq,
                            incoming: false,
                            acked,
                            ..
                        } = item
                            && *msg_seq <= seq
                        {
                            *acked = true;
                        }
                    }
                }
                Vec::new()
            }
            ChatEvent::Notice(msg) => {
                let safe = app::safe_text(&msg);
                if let ChatSessionState::Active { notice, .. } = &mut self.chat.session {
                    *notice = Some(safe.clone());
                    return vec![Effect::Announce(safe)];
                }
                Vec::new()
            }
            ChatEvent::Offer(offer) => {
                let safe_name = app::safe_text(&offer.name);
                if !offer.outgoing
                    && !self.chat_visible()
                    && matches!(self.chat.session, ChatSessionState::Active { .. })
                {
                    self.chat.unread += 1;
                }
                if let ChatSessionState::Active {
                    admission, items, ..
                } = &mut self.chat.session
                {
                    let existing = items.iter_mut().find_map(|item| match item {
                        ChatTimelineItem::Offer(o)
                            if o.id == offer.id && o.outgoing == offer.outgoing =>
                        {
                            Some(o)
                        }
                        _ => None,
                    });
                    if let Some(existing) = existing {
                        existing.name = safe_name.clone();
                        existing.bytes = offer.bytes;
                        existing.files = offer.files;
                        existing.status = ChatOfferStatus::Pending;
                    } else {
                        items.push(ChatTimelineItem::Offer(ChatOfferItem {
                            id: offer.id,
                            outgoing: offer.outgoing,
                            name: safe_name.clone(),
                            bytes: offer.bytes,
                            files: offer.files,
                            status: ChatOfferStatus::Pending,
                        }));
                    }
                    let announcement = if offer.outgoing {
                        text::chat_offer_outgoing_title(&safe_name)
                    } else {
                        text::chat_offer_incoming_title(chat_sender_label(admission), &safe_name)
                    };
                    return vec![Effect::Announce(announcement)];
                }
                Vec::new()
            }
            ChatEvent::OfferStatus {
                id: offer_id,
                outgoing,
                status,
            } => {
                let mut effects = Vec::new();
                let sanitized = match status {
                    ChatOfferStatus::Preparing { name } => ChatOfferStatus::Preparing {
                        name: app::safe_text(&name),
                    },
                    ChatOfferStatus::Failed(msg) => ChatOfferStatus::Failed(app::safe_text(&msg)),
                    other => other,
                };
                if !outgoing
                    && matches!(
                        sanitized,
                        ChatOfferStatus::Refused
                            | ChatOfferStatus::Withdrawn
                            | ChatOfferStatus::Cancelled
                            | ChatOfferStatus::Expired
                            | ChatOfferStatus::Failed(_)
                    )
                {
                    self.cancel_replace_questions_for_job(job_id, &mut effects);
                }
                if let ChatSessionState::Active { items, .. } = &mut self.chat.session {
                    let existing = items.iter_mut().find_map(|item| match item {
                        ChatTimelineItem::Offer(o)
                            if o.id == offer_id && o.outgoing == outgoing =>
                        {
                            Some(o)
                        }
                        _ => None,
                    });
                    if let Some(existing) = existing {
                        existing.status = sanitized;
                    } else if let ChatOfferStatus::Preparing { ref name } = sanitized {
                        items.push(ChatTimelineItem::Offer(ChatOfferItem {
                            id: offer_id,
                            outgoing,
                            name: name.clone(),
                            bytes: 0,
                            files: 0,
                            status: sanitized,
                        }));
                    }
                }
                effects
            }
            ChatEvent::PeerLeft => {
                let mut effects = Vec::new();
                self.cancel_replace_questions_for_job(job_id, &mut effects);
                if let ChatSessionState::Active {
                    admission, items, ..
                } = &mut self.chat.session
                {
                    let msg = text::chat_peer_left_notice(chat_sender_label(admission));
                    items.push(ChatTimelineItem::System(msg.clone()));
                    effects.push(Effect::Announce(msg));
                }
                effects
            }
        }
    }

    fn cancel_number_questions_for_job(&mut self, id: JobId, effects: &mut Vec<Effect>) {
        self.cancel_matching_questions(
            |q| matches!(q, PendingQuestion::Number { job_id, .. } if *job_id == id),
            effects,
        );
    }

    fn cancel_replace_questions_for_job(&mut self, id: JobId, effects: &mut Vec<Effect>) {
        self.cancel_matching_questions(
            |q| matches!(q, PendingQuestion::Replace { job_id, .. } if *job_id == id),
            effects,
        );
    }

    fn cancel_matching_questions(
        &mut self,
        predicate: impl Fn(&PendingQuestion) -> bool,
        effects: &mut Vec<Effect>,
    ) {
        let front_clear = self
            .questions
            .front()
            .filter(|q| predicate(q))
            .and_then(|q| match q {
                PendingQuestion::Passphrase { .. } => Some(Effect::ClearPassphraseInput),
                PendingQuestion::Number { .. } => Some(Effect::ClearNumberInput),
                PendingQuestion::PeerName { .. } => Some(Effect::ClearNameInput),
                PendingQuestion::Replace { .. } => None,
            });
        let front_matched = self.questions.front().is_some_and(&predicate);
        let mut i = 0;
        while i < self.questions.len() {
            if predicate(&self.questions[i]) {
                if let Some(q) = self.questions.remove(i) {
                    q.cancel();
                }
            } else {
                i += 1;
            }
        }
        if front_matched {
            if let Some(clear) = front_clear {
                effects.push(clear);
            }
            self.push_next_question_focus(effects);
        }
    }

    fn on_inbox_event(&mut self, job_id: JobId, event: Event) -> Vec<Effect> {
        let is_stopping = self.inbox.is_stopping();
        let folder = match &self.inbox.status {
            InboxStatus::Starting { folder, .. }
            | InboxStatus::Waiting { folder, .. }
            | InboxStatus::Receiving { folder, .. }
            | InboxStatus::Stopping { folder, .. } => folder.clone(),
            InboxStatus::Off | InboxStatus::Error { .. } => {
                cancel_event_question(event);
                return Vec::new();
            }
        };

        match event {
            Event::Finished(result) => {
                let mut effects = Vec::new();
                self.cancel_questions_for_job(job_id, &mut effects);
                // Mark any still-running incoming transfers belonging to this inbox as interrupted.
                for entry in &mut self.transfers {
                    if let TransferKind::InboxIncoming {
                        inbox_job_id,
                        peer,
                        name,
                        ..
                    } = &entry.kind
                        && *inbox_job_id == job_id
                        && entry.is_running()
                    {
                        let msg = text::incoming_interrupted_summary(name, peer);
                        entry.status = TransferStatus::Failed {
                            notice: ErrorNotice {
                                kind: FailureKind::Stopped { kept: None },
                                message: msg,
                                action: None,
                                details: String::new(),
                            },
                            kept_bytes: None,
                            discarded: false,
                            discarding: false,
                        };
                    }
                }
                match result {
                    Ok(Outcome::InboxStopped)
                    | Err(Failure {
                        kind: FailureKind::Stopped { .. },
                        ..
                    }) => {
                        self.inbox.status = InboxStatus::Off;
                        self.inbox.details_expanded = false;
                    }
                    Ok(_) => {
                        self.inbox.status = InboxStatus::Off;
                        self.inbox.details_expanded = false;
                    }
                    Err(failure) => {
                        let notice = describe_failure(&failure);
                        let msg = notice.message.clone();
                        self.inbox.status = InboxStatus::Error { folder, notice };
                        self.inbox.details_expanded = false;
                        effects.push(Effect::Announce(msg));
                    }
                }
                if self.quitting && !self.has_any_live_job() {
                    self.quit_deadline = None;
                    effects.push(Effect::CloseWindow);
                }
                effects
            }
            other if is_stopping => {
                cancel_event_question(other);
                Vec::new()
            }
            Event::Step(Step::WaitingForPeer) => {
                if matches!(self.inbox.status, InboxStatus::Starting { .. }) {
                    let safe_folder = app::safe_text(&folder.display().to_string());
                    self.inbox.status = InboxStatus::Waiting { job_id, folder };
                    return vec![Effect::Announce(text::inbox_waiting(&safe_folder))];
                }
                Vec::new()
            }
            Event::Warning(warning) => match warning {
                Warning::AddressTaken { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    let msg = text::takeover_taken(&safe_slot);
                    self.takeover_warning = Some(TakeoverWarning {
                        slot: safe_slot,
                        restored: false,
                    });
                    vec![Effect::Announce(msg)]
                }
                Warning::AddressRestored { slot } => {
                    let safe_slot = app::safe_text(&slot);
                    if let Some(warn) = &mut self.takeover_warning
                        && warn.slot == safe_slot
                    {
                        warn.restored = true;
                        let msg = text::takeover_restored(&warn.slot);
                        return vec![Effect::Announce(msg)];
                    }
                    Vec::new()
                }
                Warning::CodeNotVisible | Warning::CodeVisible | Warning::CodeEnded { .. } => {
                    Vec::new()
                }
            },
            Event::Incoming(incoming) => self.on_inbox_incoming(job_id, folder, incoming),
            Event::Ask(Question::Passphrase {
                wrong_before,
                reply,
            }) => {
                let was_empty = self.questions.is_empty();
                self.questions.push_back(PendingQuestion::Passphrase {
                    generation: None,
                    job_id: Some(job_id),
                    wrong_before,
                    reply: Some(reply),
                });
                if was_empty {
                    vec![
                        Effect::ClearPassphraseInput,
                        Effect::Focus("passphrase-input".into()),
                        Effect::Announce(text::PASSPHRASE_PROMPT_ANNOUNCEMENT.to_owned()),
                    ]
                } else {
                    Vec::new()
                }
            }
            Event::Ask(other) => {
                cancel_event_question(Event::Ask(other));
                Vec::new()
            }
            Event::Step(_)
            | Event::Code(_)
            | Event::Progress { .. }
            | Event::Diagnostic(_)
            | Event::Chat(_) => Vec::new(),
        }
    }

    fn on_inbox_incoming(
        &mut self,
        inbox_job_id: JobId,
        inbox_folder: PathBuf,
        incoming: Incoming,
    ) -> Vec<Effect> {
        let peer = app::safe_text(&incoming.peer);
        let name = app::safe_text(&incoming.name);
        let title = text::incoming_title(&name, &peer);

        let entry_idx = if let Some(idx) = self.transfers.iter().position(|t| {
            matches!(
                &t.kind,
                TransferKind::InboxIncoming {
                    inbox_job_id: jid,
                    incoming_id,
                    ..
                } if *jid == inbox_job_id && *incoming_id == incoming.id
            )
        }) {
            idx
        } else {
            let entry_id = self.alloc_job_id();
            self.transfers.insert(
                0,
                TransferEntry {
                    id: entry_id,
                    kind: TransferKind::InboxIncoming {
                        inbox_job_id,
                        incoming_id: incoming.id,
                        peer: peer.clone(),
                        name: name.clone(),
                    },
                    title,
                    status: TransferStatus::Running {
                        step: Step::Preparing,
                        code: None,
                        code_expires_at: None,
                        code_not_visible: false,
                        done: 0,
                        total: incoming.bytes,
                        stopping: false,
                    },
                    details_expanded: false,
                    info_note: None,
                },
            );
            0
        };

        let clear_active_reception = |status: &mut InboxStatus, id: u64, folder: PathBuf| {
            if matches!(status, InboxStatus::Receiving { incoming_id, .. } if *incoming_id == id) {
                *status = InboxStatus::Waiting {
                    job_id: inbox_job_id,
                    folder,
                };
            }
        };

        match incoming.status {
            IncomingStatus::Waiting => {
                // `Waiting` arrives when a second sender waits for its turn while an active
                // transfer is running; do not clobber an active `InboxStatus::Receiving`.
                if !matches!(self.inbox.status, InboxStatus::Receiving { .. }) {
                    self.inbox.status = InboxStatus::Receiving {
                        job_id: inbox_job_id,
                        folder: inbox_folder,
                        incoming_id: incoming.id,
                        peer,
                        name,
                    };
                }
                if let TransferStatus::Running { step, total, .. } =
                    &mut self.transfers[entry_idx].status
                {
                    *step = Step::WaitingForTurn;
                    *total = incoming.bytes;
                }
                Vec::new()
            }
            IncomingStatus::Receiving { done, total } => {
                self.inbox.status = InboxStatus::Receiving {
                    job_id: inbox_job_id,
                    folder: inbox_folder,
                    incoming_id: incoming.id,
                    peer,
                    name,
                };
                if let TransferStatus::Running {
                    step,
                    done: d,
                    total: t,
                    ..
                } = &mut self.transfers[entry_idx].status
                {
                    *step = Step::Transferring;
                    *d = done;
                    *t = total;
                }
                Vec::new()
            }
            IncomingStatus::Received {
                folder,
                path,
                files,
                bytes,
            } => {
                clear_active_reception(&mut self.inbox.status, incoming.id, inbox_folder);
                let summary = text::incoming_received_summary(
                    &name,
                    &peer,
                    &app::format_file_count(files),
                    &app::format_size(bytes),
                );
                self.transfers[entry_idx].status =
                    TransferStatus::Done(TransferOutcome::InboxReceived {
                        peer,
                        name,
                        folder,
                        path,
                        files,
                        bytes,
                        identical: false,
                    });
                vec![Effect::Announce(summary)]
            }
            IncomingStatus::Identical { folder, path } => {
                clear_active_reception(&mut self.inbox.status, incoming.id, inbox_folder);
                let summary = text::incoming_identical_summary(&name, &peer);
                self.transfers[entry_idx].status =
                    TransferStatus::Done(TransferOutcome::InboxReceived {
                        peer,
                        name,
                        folder,
                        path,
                        files: 0,
                        bytes: incoming.bytes,
                        identical: true,
                    });
                vec![Effect::Announce(summary)]
            }
            IncomingStatus::Refused(reason) => {
                clear_active_reception(&mut self.inbox.status, incoming.id, inbox_folder);
                let msg =
                    text::incoming_refused_summary(&name, &peer, incoming_refusal_reason(reason));
                self.transfers[entry_idx].status = TransferStatus::Failed {
                    notice: ErrorNotice {
                        kind: FailureKind::PeerRefused { peer, reason },
                        message: msg.clone(),
                        action: None,
                        details: String::new(),
                    },
                    kept_bytes: None,
                    discarded: false,
                    discarding: false,
                };
                vec![Effect::Announce(msg)]
            }
            IncomingStatus::Interrupted => {
                clear_active_reception(&mut self.inbox.status, incoming.id, inbox_folder);
                let msg = text::incoming_interrupted_summary(&name, &peer);
                self.transfers[entry_idx].status = TransferStatus::Failed {
                    notice: ErrorNotice {
                        kind: FailureKind::Lost { kept: None },
                        message: msg.clone(),
                        action: None,
                        details: String::new(),
                    },
                    kept_bytes: None,
                    discarded: false,
                    discarding: false,
                };
                vec![Effect::Announce(msg)]
            }
            IncomingStatus::Failed(details) => {
                clear_active_reception(&mut self.inbox.status, incoming.id, inbox_folder);
                let safe_details = app::safe_text(&details);
                let msg = text::incoming_failed_summary(&name, &peer);
                let action = (!safe_details.is_empty()).then_some(ErrorAction::CopyDetails);
                self.transfers[entry_idx].status = TransferStatus::Failed {
                    notice: ErrorNotice {
                        kind: FailureKind::Other,
                        message: msg.clone(),
                        action,
                        details: safe_details,
                    },
                    kept_bytes: None,
                    discarded: false,
                    discarding: false,
                };
                vec![Effect::Announce(msg)]
            }
        }
    }

    /// Submits the user's typed confirmation number for the active `Number` question.
    pub fn submit_number(&mut self, typed: &str) -> Vec<Effect> {
        // An incomplete number would use up one of the three attempts.
        let Some(number) = complete_number(typed) else {
            return Vec::new();
        };
        if !matches!(self.questions.front(), Some(PendingQuestion::Number { .. })) {
            return vec![Effect::ClearNumberInput];
        }
        if let Some(PendingQuestion::Number {
            job_id,
            operation,
            mine,
            mut reply,
            ..
        }) = self.questions.pop_front()
        {
            // The other person may still need to hear this machine's number.
            self.remember_own_number(OwnNumber {
                job_id,
                operation,
                mine,
            });
            if let Some(r) = reply.take() {
                r.answer(number);
            }
        }
        let mut effects = vec![Effect::ClearNumberInput];
        self.push_next_question_focus(&mut effects);
        effects
    }

    /// Cancels the active `Number` confirmation dialog.
    pub fn cancel_number(&mut self) -> Vec<Effect> {
        if !matches!(self.questions.front(), Some(PendingQuestion::Number { .. })) {
            return vec![Effect::ClearNumberInput];
        }
        if let Some(question) = self.questions.pop_front() {
            question.cancel();
        }
        let mut effects = vec![Effect::ClearNumberInput];
        self.push_next_question_focus(&mut effects);
        effects
    }

    /// Answers the active `Replace` confirmation dialog (`true` = replace, `false` = cancel).
    pub fn answer_replace(&mut self, replace: bool) -> Vec<Effect> {
        if !matches!(
            self.questions.front(),
            Some(PendingQuestion::Replace { .. })
        ) {
            return Vec::new();
        }
        #[cfg(test)]
        {
            self.last_replace_answer = Some(replace);
        }
        if let Some(PendingQuestion::Replace { mut reply, .. }) = self.questions.pop_front()
            && let Some(r) = reply.take()
        {
            r.answer(replace);
        }
        let mut effects = Vec::new();
        self.push_next_question_focus(&mut effects);
        effects
    }

    /// Validates and submits a local peer name for the active `PeerName` question.
    pub fn submit_peer_name(&mut self, candidate: &str) -> Vec<Effect> {
        let trimmed = candidate.trim();
        if let Err(err) = app::check_name(trimmed) {
            let safe = app::safe_text(&err);
            if let Some(PendingQuestion::PeerName {
                validation_error, ..
            }) = self.questions.front_mut()
            {
                *validation_error = Some(safe.clone());
            }
            return vec![Effect::Announce(safe)];
        }
        if !matches!(
            self.questions.front(),
            Some(PendingQuestion::PeerName { .. })
        ) {
            return vec![Effect::ClearNameInput];
        }
        if let Some(PendingQuestion::PeerName { mut reply, .. }) = self.questions.pop_front()
            && let Some(r) = reply.take()
        {
            r.answer(trimmed.to_owned());
        }
        let mut effects = vec![Effect::ClearNameInput];
        self.push_next_question_focus(&mut effects);
        effects
    }

    /// Clears inline validation error on the active `PeerName` question.
    pub fn clear_peer_name_error(&mut self) {
        if let Some(PendingQuestion::PeerName {
            validation_error, ..
        }) = self.questions.front_mut()
        {
            *validation_error = None;
        }
    }

    /// Cancels the active `PeerName` question.
    pub fn cancel_peer_name(&mut self) -> Vec<Effect> {
        if !matches!(
            self.questions.front(),
            Some(PendingQuestion::PeerName { .. })
        ) {
            return vec![Effect::ClearNameInput];
        }
        if let Some(question) = self.questions.pop_front() {
            question.cancel();
        }
        let mut effects = vec![Effect::ClearNameInput];
        self.push_next_question_focus(&mut effects);
        effects
    }

    /// Records an updated window size in `gui.toml` when it changes significantly.
    pub fn on_window_resized(&mut self, width: f32, height: f32) -> Vec<Effect> {
        if self.is_demo_scene || self.quitting || !width.is_finite() || !height.is_finite() {
            return Vec::new();
        }
        let next = [width.round(), height.round()];
        let candidate = GuiSettings {
            window_size: Some(next),
            ..self.settings.clone()
        }
        .sanitized();
        if candidate.window_size == self.settings.window_size {
            return Vec::new();
        }
        self.settings = candidate.clone();
        vec![Effect::SaveSettings(candidate)]
    }

    fn alloc_job_id(&mut self) -> JobId {
        let id = self.next_job_id;
        self.next_job_id = self.next_job_id.wrapping_add(1).max(1);
        id
    }

    fn remember_destination(&mut self, folder: PathBuf) -> Vec<Effect> {
        if self.settings.last_destination.as_ref() == Some(&folder) {
            return Vec::new();
        }
        self.settings.last_destination = Some(folder);
        vec![Effect::SaveSettings(self.settings.clone())]
    }

    fn clear_startup_passphrase_prompts(&mut self) -> bool {
        let mut removed = false;
        let mut i = 0;
        while i < self.questions.len() {
            if matches!(
                self.questions[i],
                PendingQuestion::Passphrase { job_id: None, .. }
            ) {
                if let Some(q) = self.questions.remove(i) {
                    q.cancel();
                }
                removed = true;
            } else {
                i += 1;
            }
        }
        removed
    }

    fn cancel_questions_for_job(&mut self, id: JobId, effects: &mut Vec<Effect>) {
        let front_clear = self
            .questions
            .front()
            .filter(|q| q.belongs_to_job(id))
            .and_then(|q| match q {
                PendingQuestion::Passphrase { .. } => Some(Effect::ClearPassphraseInput),
                PendingQuestion::Number { .. } => Some(Effect::ClearNumberInput),
                PendingQuestion::PeerName { .. } => Some(Effect::ClearNameInput),
                PendingQuestion::Replace { .. } => None,
            });
        let front_was_job = self.questions.front().is_some_and(|q| q.belongs_to_job(id));
        let mut i = 0;
        while i < self.questions.len() {
            if self.questions[i].belongs_to_job(id) {
                if let Some(q) = self.questions.remove(i) {
                    q.cancel();
                }
            } else {
                i += 1;
            }
        }
        if front_was_job {
            if let Some(clear) = front_clear {
                effects.push(clear);
            }
            self.push_next_question_focus(effects);
        }
    }

    fn push_next_question_focus(&self, effects: &mut Vec<Effect>) {
        if let Some(next) = self.questions.front() {
            let announcement = match next {
                PendingQuestion::Passphrase { wrong_before, .. } => {
                    effects.push(Effect::ClearPassphraseInput);
                    if *wrong_before {
                        text::PASSPHRASE_WRONG.to_owned()
                    } else {
                        text::PASSPHRASE_PROMPT_ANNOUNCEMENT.to_owned()
                    }
                }
                PendingQuestion::Number { .. } => {
                    effects.push(Effect::ClearNumberInput);
                    text::NUMBER_PROMPT_ANNOUNCEMENT.to_owned()
                }
                PendingQuestion::PeerName { issue, .. } => {
                    effects.push(Effect::ClearNameInput);
                    peer_name_issue_message(issue)
                }
                PendingQuestion::Replace { .. } => text::REPLACE_PROMPT_ANNOUNCEMENT.to_owned(),
            };
            if let Some(key) = next.focus_key() {
                effects.push(Effect::Focus(key.into()));
            }
            effects.push(Effect::Announce(announcement));
        }
    }
}

/// The six digits of a completely typed confirmation number, without the spaces or
/// dashes people put between them.
pub fn complete_number(typed: &str) -> Option<String> {
    let digits: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    (digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(digits)
}

fn cancel_event_question(event: Event) {
    if let Event::Ask(question) = event {
        match question {
            Question::Number { reply, .. } | Question::PeerName { reply, .. } => reply.cancel(),
            Question::Replace { reply, .. } => reply.answer(false),
            Question::Passphrase { reply, .. } => reply.cancel(),
        }
    }
}

pub fn safe_path_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string());
    app::safe_text(&raw)
}

fn sanitize_machine(machine: Machine) -> Machine {
    let relay = match machine.relay {
        RelayInfo::Public => RelayInfo::Public,
        RelayInfo::DirectOnly => RelayInfo::DirectOnly,
        RelayInfo::Custom(url) => RelayInfo::Custom(app::safe_text(&url)),
    };
    Machine {
        name: app::safe_text(&machine.name),
        short_key: app::safe_text(&machine.short_key),
        protected: machine.protected,
        relay,
    }
}

fn sanitize_peer(peer: Peer) -> Peer {
    Peer {
        name: app::safe_text(&peer.name),
        short_key: app::safe_text(&peer.short_key),
        announced: app::safe_text(&peer.announced),
        paired_date: app::safe_text(&peer.paired_date),
    }
}

/// Human-readable summary line for a slice of [`PingSample`]s.
pub fn format_ping_summary(peer: &str, samples: &[PingSample]) -> Option<String> {
    if samples.is_empty() {
        return None;
    }
    let mut min_ms = f64::INFINITY;
    let mut max_ms = 0.0_f64;
    let mut sum_ms = 0.0_f64;
    for s in samples {
        min_ms = min_ms.min(s.rtt_ms);
        max_ms = max_ms.max(s.rtt_ms);
        sum_ms += s.rtt_ms;
    }
    let avg_ms = sum_ms / samples.len() as f64;
    let route = samples
        .last()
        .map(|s| format!("{}, {}", s.route, s.carrier))
        .unwrap_or_else(|| "unknown".into());
    Some(text::diag_ping_summary(
        peer,
        samples.len(),
        min_ms,
        avg_ms,
        max_ms,
        &route,
    ))
}

/// Plain-English label for a [`BenchDirection`].
pub const fn bench_direction_label(direction: BenchDirection) -> &'static str {
    match direction {
        BenchDirection::Upload => text::DIAG_BENCH_DIR_UPLOAD,
        BenchDirection::Download => text::DIAG_BENCH_DIR_DOWNLOAD,
        BenchDirection::Both => text::DIAG_BENCH_DIR_BOTH,
    }
}

pub fn chat_sender_label(admission: &ChatAdmission) -> &str {
    match admission {
        ChatAdmission::PairedMachine { peer } => peer.as_str(),
        ChatAdmission::Code => text::CHAT_PEER_FALLBACK,
    }
}

fn cancel_active_chat_offers(items: &mut [ChatTimelineItem]) {
    for item in items {
        if let ChatTimelineItem::Offer(offer) = item
            && offer.is_active()
        {
            offer.status = ChatOfferStatus::Cancelled;
        }
    }
}

fn count_unacked_messages(items: &[ChatTimelineItem]) -> usize {
    items
        .iter()
        .filter(|item| {
            matches!(
                item,
                ChatTimelineItem::Message {
                    incoming: false,
                    acked: false,
                    ..
                }
            )
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_machine() -> Machine {
        Machine {
            name: "laptop".into(),
            short_key: "1234abcd".into(),
            protected: false,
            relay: RelayInfo::Public,
        }
    }

    fn sample_peers() -> Vec<Peer> {
        vec![Peer {
            name: "nas".into(),
            short_key: "abcd5678".into(),
            announced: "nas".into(),
            paired_date: "2026-12-03".into(),
        }]
    }

    fn ready_state() -> AppState {
        let mut state = AppState::new();
        let generation = state.begin_initial_load().unwrap();
        state.on_loaded(
            generation,
            sample_machine(),
            sample_peers(),
            GuiSettings::default(),
        );
        state
    }

    #[test]
    fn load_retry_generation_guard_and_sanitize_transitions() {
        let mut state = AppState::new();
        assert_eq!(state.load, LoadState::Loading);

        let gen1 = state.begin_initial_load().expect("first load starts");
        assert!(state.begin_initial_load().is_none());
        assert!(state.retry_load().is_empty());

        let effects = state.on_load_failed(
            gen1,
            Failure {
                kind: FailureKind::Passphrase,
                details: "wrong passphrase".into(),
            },
        );
        assert!(matches!(state.load, LoadState::Failed(_)));
        assert!(!state.load_in_flight);
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::ClearPassphraseInput))
        );

        state.toggle_details();
        assert!(state.details_expanded);
        let copy_effects = state.copy_error_details();
        assert!(
            copy_effects
                .iter()
                .any(|e| matches!(e, Effect::CopyText(s) if s == "wrong passphrase"))
        );
        assert_eq!(state.status_banner.as_deref(), Some(text::DETAILS_COPIED));
        state.dismiss_status_banner();
        assert!(state.status_banner.is_none());

        let retry = state.retry_load();
        assert_eq!(state.load, LoadState::Loading);
        assert!(state.load_in_flight);
        let gen2 = state.load_generation;
        assert_ne!(gen1, gen2);
        assert!(matches!(retry.as_slice(), [Effect::ReloadInitial(g)] if *g == gen2));
        assert!(state.retry_load().is_empty());

        // Stale completion from gen1 must be ignored.
        state.on_loaded(
            gen1,
            sample_machine(),
            sample_peers(),
            GuiSettings::default(),
        );
        assert_eq!(state.load, LoadState::Loading);
        assert!(state.machine.is_none());

        // Current generation completion succeeds, sanitizes fields, and clears any passphrase prompt.
        let mut dirty_machine = sample_machine();
        dirty_machine.name = "lap\x1b[31mtop".into();
        dirty_machine.relay = RelayInfo::Custom("https://relay\u{202e}.example".into());
        let mut dirty_peers = sample_peers();
        dirty_peers[0].name = "nas\x1b[0m".into();
        state.questions.push_back(PendingQuestion::Passphrase {
            generation: Some(gen2),
            job_id: None,
            wrong_before: false,
            reply: None,
        });

        let loaded_effects =
            state.on_loaded(gen2, dirty_machine, dirty_peers, GuiSettings::default());
        assert_eq!(state.load, LoadState::Ready);
        assert!(!state.load_in_flight);
        assert!(state.questions.is_empty());
        assert!(
            loaded_effects
                .iter()
                .any(|e| matches!(e, Effect::ClearPassphraseInput))
        );
        let m = state.machine.as_ref().expect("machine loaded");
        assert!(!m.name.contains('\x1b'));
        assert!(matches!(&m.relay, RelayInfo::Custom(u) if !u.contains('\u{202e}')));
        assert!(!state.peers[0].name.contains('\x1b'));
    }

    #[test]
    fn demo_scene_never_triggers_initial_load() {
        let mut demo = AppState::demo_main(true);
        assert!(demo.is_demo_scene);
        assert!(demo.begin_initial_load().is_none());
    }

    #[test]
    fn drop_multiple_items_is_refused_and_single_item_opens_picker() {
        let mut state = ready_state();
        let multi = state.on_paths_dropped(&[PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(
            state.drop_error.as_deref(),
            Some(text::DROP_MULTIPLE_REFUSED)
        );
        assert!(state.modal.is_none());
        assert!(
            multi
                .iter()
                .any(|e| matches!(e, Effect::Announce(m) if m == text::DROP_MULTIPLE_REFUSED))
        );

        let single = state.on_paths_dropped(&[PathBuf::from("/tmp/photos")]);
        assert!(state.drop_error.is_none());
        assert_eq!(state.files.item, Some(PathBuf::from("/tmp/photos")));
        assert!(state.transfers.is_empty());
        assert!(
            single
                .iter()
                .any(|e| matches!(e, Effect::Focus(k) if k == "send-confirm"))
        );

        let started = state.confirm_send_with_code();
        assert!(state.modal.is_none());
        assert_eq!(state.transfers.len(), 1);
        assert!(started.iter().any(|e| matches!(
            e,
            Effect::StartJob {
                request: Request::SendWithCode { .. },
                ..
            }
        )));
    }

    #[test]
    fn receive_code_validates_before_connecting_and_supports_stop_resume_discard() {
        let mut state = ready_state();
        let dir = tempfile::tempdir().unwrap();
        state.open_receive_code();
        state.files.folder = Some(dir.path().to_path_buf());

        // Bad code is rejected before any StartJob effect.
        let bad = state.submit_receive_code("only two");
        assert!(!bad.iter().any(|e| matches!(e, Effect::StartJob { .. })));
        assert!(state.files.code_error.is_some());

        // Valid code starts ReceiveWithCode and clears input.
        let good =
            state.submit_receive_code("Code: abacus abdomen abdominal abide abiding ability");
        assert!(state.modal.is_none());
        assert!(good.iter().any(|e| matches!(e, Effect::ClearReceiveInput)));
        let job_id = state.transfers[0].id;

        // Progress arrives, then user stops -> events arriving after stop are ignored until Finished.
        state.on_job_event(
            job_id,
            Event::Progress {
                done: 1024,
                total: 4096,
            },
            10.0,
        );
        let stop_fx = state.stop_transfer(job_id);
        assert!(
            stop_fx
                .iter()
                .any(|e| matches!(e, Effect::StopJob(id) if *id == job_id))
        );

        // Stray progress/step/code events arriving after stop must be ignored.
        state.on_job_event(job_id, Event::Step(Step::Publishing), 11.0);
        state.on_job_event(
            job_id,
            Event::Progress {
                done: 4096,
                total: 4096,
            },
            11.5,
        );
        assert!(matches!(
            state.transfers[0].status,
            TransferStatus::Running {
                step: Step::Registering,
                done: 1024,
                stopping: true,
                ..
            }
        ));

        // Finished with Stopped { kept: Some(1024) } enables Resume and Discard.
        state.on_job_event(
            job_id,
            Event::Finished(Err(Failure {
                kind: FailureKind::Stopped { kept: Some(1024) },
                details: "stopped".into(),
            })),
            12.0,
        );
        assert!(state.transfers[0].can_resume());

        // Stray events arriving after Finished must also be ignored.
        state.on_job_event(job_id, Event::Step(Step::Transferring), 13.0);
        assert!(matches!(
            state.transfers[0].status,
            TransferStatus::Failed {
                kept_bytes: Some(1024),
                ..
            }
        ));

        // Discard sets discarding=true, blocking concurrent Resume/Discard until completion.
        let discard_fx = state.discard_transfer(job_id);
        assert!(
            discard_fx
                .iter()
                .any(|e| matches!(e, Effect::DiscardPartial { id, .. } if *id == job_id))
        );
        assert!(!state.transfers[0].can_resume());
        assert!(state.discard_transfer(job_id).is_empty());
        assert!(state.resume_transfer(job_id).is_empty());

        // Failed discard clears discarding=false so user can retry or resume.
        state.on_discard_finished(
            job_id,
            Err(Failure {
                kind: FailureKind::Destination,
                details: "busy".into(),
            }),
        );
        assert!(state.transfers[0].can_resume());

        // Successful discard removes kept data and clears the held code from memory.
        let discard_fx2 = state.discard_transfer(job_id);
        assert!(
            discard_fx2
                .iter()
                .any(|e| matches!(e, Effect::DiscardPartial { id, .. } if *id == job_id))
        );
        state.on_discard_finished(job_id, Ok(()));
        assert!(!state.transfers[0].can_resume());
        assert!(matches!(
            state.transfers[0].kind,
            TransferKind::ReceiveWithCode { code: None, .. }
        ));
    }

    #[test]
    fn queued_question_cancel_preserves_front_input_and_failed_pair_respects_single_pairing_limit()
    {
        let mut state = ready_state();
        // Switching from Receive to Send clears the code field.
        state.open_receive_code();
        let picker_fx = state.open_send_picker(PathBuf::from("/tmp/a.txt"));
        assert!(
            picker_fx
                .iter()
                .any(|e| matches!(e, Effect::ClearReceiveInput))
        );
        state.confirm_send_with_code();
        let job1 = state.transfers[0].id;
        state.open_send_picker(PathBuf::from("/tmp/b.txt"));
        state.confirm_send_with_code();
        let job2 = state.transfers[0].id;

        // Queue Number questions for job1 (front) and job2 (back).
        state.questions.push_back(PendingQuestion::Number {
            job_id: job1,
            operation: "Sending a.txt".into(),
            mine: "111 222".into(),
            attempts_left: 3,
            reply: None,
        });
        state.questions.push_back(PendingQuestion::Number {
            job_id: job2,
            operation: "Sending b.txt".into(),
            mine: "333 444".into(),
            attempts_left: 3,
            reply: None,
        });

        // Stopping job2 (non-front) must NOT clear job1's active Number input!
        let stop2 = state.stop_transfer(job2);
        assert!(
            !stop2.iter().any(|e| matches!(e, Effect::ClearNumberInput)),
            "cancelling queued question must not wipe active front input"
        );
        assert_eq!(state.questions.len(), 1);

        // Queue another job behind job1, then stop job1 (front) -> clears input & promotes/announces next.
        state.questions.push_back(PendingQuestion::Number {
            job_id: 99,
            operation: "Sending c.txt".into(),
            mine: "555 666".into(),
            attempts_left: 3,
            reply: None,
        });
        let stop1 = state.stop_transfer(job1);
        assert!(stop1.iter().any(|e| matches!(e, Effect::ClearNumberInput)));
        assert!(stop1.iter().any(
            |e| matches!(e, Effect::Announce(msg) if msg == text::NUMBER_PROMPT_ANNOUNCEMENT)
        ));
        assert_eq!(state.questions.len(), 1);

        // Stopping a job with an active code drops the code immediately; Step::Connecting also drops it.
        state.open_send_picker(PathBuf::from("/tmp/c.txt"));
        state.confirm_send_with_code();
        let job3 = state.transfers[0].id;
        let code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
        state.on_job_event(job3, Event::Code(code.clone()), 5.0);
        state.on_job_event(job3, Event::Step(Step::Connecting), 6.0);
        assert!(matches!(
            state.transfers[0].status,
            TransferStatus::Running { code: None, .. }
        ));
        state.on_job_event(job3, Event::Code(code), 7.0);
        state.stop_transfer(job3);
        assert!(matches!(
            state.transfers[0].status,
            TransferStatus::Running {
                code: None,
                stopping: true,
                ..
            }
        ));

        // Failed pairing recovery action must NOT bypass the 1-pairing-at-a-time limit.
        state.open_pair_modal();
        state.start_pair_create_code();
        let failed_pair_id = state.transfers[0].id;
        state.on_job_event(
            failed_pair_id,
            Event::Finished(Err(Failure {
                kind: FailureKind::NoAnswer,
                details: "timeout".into(),
            })),
            10.0,
        );
        assert!(!state.has_active_pairing());

        // Start a second active pairing.
        state.open_pair_modal();
        state.start_pair_create_code();
        assert!(state.has_active_pairing());

        // Clicking TryAgain or NewCode on the failed pairing card must be blocked without dismissing it.
        let retry_fx = state.trigger_transfer_action(failed_pair_id, ErrorAction::TryAgain);
        assert!(
            !retry_fx
                .iter()
                .any(|e| matches!(e, Effect::StartJob { .. }))
        );
        assert!(state.transfers.iter().any(|t| t.id == failed_pair_id));
        let new_code_fx = state.trigger_transfer_action(failed_pair_id, ErrorAction::NewCode);
        assert!(state.modal.is_none());
        assert!(
            new_code_fx
                .iter()
                .any(|e| matches!(e, Effect::Announce(m) if m == text::PAIR_ALREADY_RUNNING))
        );
        assert!(state.transfers.iter().any(|t| t.id == failed_pair_id));
    }

    #[test]
    fn code_countdown_and_copy_secret_and_single_pairing_limit() {
        let mut state = ready_state();
        state.open_pair_modal();
        let fx = state.start_pair_create_code();
        assert!(fx.iter().any(|e| matches!(
            e,
            Effect::StartJob {
                request: Request::Pair { code: None },
                ..
            }
        )));
        assert!(state.has_active_pairing());

        // Second pairing request is refused while one is active.
        state.open_pair_modal();
        assert!(state.modal.is_none());
        assert_eq!(
            state.status_banner.as_deref(),
            Some(text::PAIR_ALREADY_RUNNING)
        );

        // Generated code starts countdown and uses CopySecret.
        let id = state.transfers[0].id;
        let code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
        let code_fx = state.on_job_event(id, Event::Code(code), 100.0);
        assert!(
            code_fx
                .iter()
                .any(|e| matches!(e, Effect::ScheduleCountdownTick))
        );
        assert!(state.has_active_countdown());
        assert_eq!(state.transfers[0].remaining_code_secs(100.0), Some(300));
        assert!(!state.on_clock_tick(100.4).0);
        assert!(state.on_clock_tick(101.0).0);
        assert_eq!(state.transfers[0].remaining_code_secs(101.0), Some(299));

        let copy_fx = state.copy_transfer_code(id);
        assert!(copy_fx.iter().any(|e| matches!(e, Effect::CopySecret(_))));

        // Pairing completion triggers RefreshPeers and clears active pairing lock.
        let done_fx = state.on_job_event(
            id,
            Event::Finished(Ok(Outcome::Paired {
                peer: Peer {
                    name: "nas-new".into(),
                    short_key: "11223344".into(),
                    announced: "nas-new".into(),
                    paired_date: "2026-12-30".into(),
                },
                confirmed: false,
            })),
            120.0,
        );
        assert!(!state.has_active_pairing());
        assert!(!state.has_active_countdown());
        assert!(done_fx.iter().any(|e| matches!(e, Effect::RefreshPeers)));
    }

    #[test]
    fn send_to_peer_and_peer_not_receiving_fallback_to_code() {
        let mut state = ready_state();
        state.open_send_picker(PathBuf::from("/tmp/photos"));
        let start_fx = state.confirm_send_to_peer("nas".into());
        assert!(start_fx.iter().any(|e| matches!(
            e,
            Effect::StartJob {
                request: Request::SendToPeer { peer, .. },
                ..
            } if peer == "nas"
        )));
        let id = state.transfers[0].id;
        assert_eq!(state.transfers[0].title, "photos → nas");

        // PeerNotReceiving offers SendWithCode, which re-starts with the same path.
        state.on_job_event(
            id,
            Event::Finished(Err(Failure {
                kind: FailureKind::PeerNotReceiving { peer: "nas".into() },
                details: "not receiving".into(),
            })),
            10.0,
        );
        let fallback_fx = state.trigger_transfer_action(id, ErrorAction::SendWithCode);
        assert!(fallback_fx.iter().any(|e| matches!(
            e,
            Effect::StartJob {
                request: Request::SendWithCode { path },
                ..
            } if path == Path::new("/tmp/photos")
        )));
    }

    #[test]
    fn inbox_starts_off_asks_folder_first_time_tracks_incoming_and_takeover() {
        let mut state = ready_state();
        assert_eq!(state.inbox.status, InboxStatus::Off);
        assert!(state.inbox.folder.is_none());

        // First toggle asks for a folder (never auto-starts from gui.toml).
        let ask_fx = state.toggle_inbox();
        assert!(ask_fx.iter().any(|e| matches!(
            e,
            Effect::OpenFolderDialog {
                purpose: FolderPurpose::InboxDestination,
                ..
            }
        )));

        let folder = PathBuf::from("/tmp/inbox");
        let start_fx = state.on_folder_chosen(FolderPurpose::InboxDestination, folder.clone());
        let inbox_id = match start_fx.iter().find_map(|e| match e {
            Effect::StartJob {
                id,
                request: Request::Inbox { .. },
            } => Some(*id),
            _ => None,
        }) {
            Some(id) => id,
            None => panic!("expected StartJob(Inbox)"),
        };
        assert!(matches!(state.inbox.status, InboxStatus::Starting { .. }));

        // WaitingForPeer transitions to Waiting; idle inbox does NOT count as running operation!
        state.on_job_event(inbox_id, Event::Step(Step::WaitingForPeer), 5.0);
        assert!(matches!(state.inbox.status, InboxStatus::Waiting { .. }));
        assert_eq!(state.active_operation_count(), 0);
        assert!(state.has_any_live_job());

        // Takeover warning stays visible even after AddressRestored until dismissed.
        state.on_job_event(
            inbox_id,
            Event::Warning(Warning::AddressTaken {
                slot: "default".into(),
            }),
            6.0,
        );
        assert_eq!(
            state.takeover_warning,
            Some(TakeoverWarning {
                slot: "default".into(),
                restored: false,
            })
        );
        state.on_job_event(
            inbox_id,
            Event::Warning(Warning::AddressRestored {
                slot: "default".into(),
            }),
            7.0,
        );
        assert_eq!(
            state.takeover_warning,
            Some(TakeoverWarning {
                slot: "default".into(),
                restored: true,
            })
        );
        state.dismiss_takeover_warning();
        assert!(state.takeover_warning.is_none());

        // Active incoming transfer counts as a running operation and reveals on completion.
        state.on_job_event(
            inbox_id,
            Event::Incoming(Incoming {
                id: 7,
                peer: "nas".into(),
                name: "report.pdf".into(),
                bytes: 2048,
                status: IncomingStatus::Receiving {
                    done: 1024,
                    total: 2048,
                },
            }),
            8.0,
        );
        assert!(matches!(state.inbox.status, InboxStatus::Receiving { .. }));
        assert_eq!(state.active_operation_count(), 1);

        state.on_job_event(
            inbox_id,
            Event::Incoming(Incoming {
                id: 7,
                peer: "nas".into(),
                name: "report.pdf".into(),
                bytes: 2048,
                status: IncomingStatus::Received {
                    folder: folder.clone(),
                    path: folder.join("report.pdf"),
                    files: 1,
                    bytes: 2048,
                },
            }),
            9.0,
        );
        assert!(matches!(state.inbox.status, InboxStatus::Waiting { .. }));
        assert_eq!(state.active_operation_count(), 0);
        let inc_entry_id = state.transfers[0].id;
        assert!(
            state
                .reveal_transfer(inc_entry_id)
                .iter()
                .any(|e| matches!(e, Effect::RevealPath(p) if *p == folder.join("report.pdf")))
        );

        // Second toggle turns off, third toggle reuses session folder without re-asking.
        let stop_fx = state.toggle_inbox();
        assert!(
            stop_fx
                .iter()
                .any(|e| matches!(e, Effect::StopJob(id) if *id == inbox_id))
        );
        state.on_job_event(inbox_id, Event::Finished(Ok(Outcome::InboxStopped)), 10.0);
        assert_eq!(state.inbox.status, InboxStatus::Off);

        let restart_fx = state.toggle_inbox();
        assert!(restart_fx.iter().any(|e| matches!(
            e,
            Effect::StartJob {
                request: Request::Inbox { .. },
                ..
            }
        )));
    }

    #[test]
    fn rename_and_remove_are_blocked_during_pairing_and_validate_names() {
        let mut state = ready_state();
        state.open_rename_machine();
        let bad = state.submit_rename("bad/name");
        assert!(!bad.iter().any(|e| matches!(e, Effect::RenameMachine(_))));
        let good = state.submit_rename("workstation");
        assert!(
            good.iter()
                .any(|e| matches!(e, Effect::RenameMachine(n) if n == "workstation"))
        );
        state.on_machine_renamed("workstation".into(), Ok(()));
        assert_eq!(state.machine.as_ref().unwrap().name, "workstation");
        assert!(state.modal.is_none());

        // Start a pairing -> rename/remove peer actions are blocked and open peer modals close.
        state.open_remove_peer("nas".into());
        assert!(matches!(state.modal, Some(Modal::RemovePeer { .. })));
        state.start_pair_job(None);
        assert!(state.modal.is_none());
        assert!(state.open_rename_peer("nas".into()).is_empty());
        assert!(state.open_remove_peer("nas".into()).is_empty());
    }

    #[test]
    fn quitting_closes_immediately_when_idle_silently_stops_idle_inbox_and_confirms_when_busy() {
        // 1. Truly idle -> closes immediately.
        let mut idle = ready_state();
        let (close_now, fx) = idle.on_close_requested(1.0);
        assert!(close_now);
        assert!(fx.is_empty());

        // 2. Idle inbox only -> NO QuitConfirm modal, stops inbox silently, closes on Finished.
        let mut with_inbox = ready_state();
        let start_fx = with_inbox
            .on_folder_chosen(FolderPurpose::InboxDestination, PathBuf::from("/tmp/inbox"));
        let inbox_id = start_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob { id, .. } => Some(*id),
                _ => None,
            })
            .unwrap();
        with_inbox.on_job_event(inbox_id, Event::Step(Step::WaitingForPeer), 2.0);

        let (close_now, fx) = with_inbox.on_close_requested(3.0);
        assert!(!close_now);
        assert!(with_inbox.modal.is_none());
        assert!(with_inbox.quitting);
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::StopJob(id) if *id == inbox_id))
        );
        assert!(fx.iter().any(|e| matches!(e, Effect::ScheduleQuitTimeout)));

        let fin_fx =
            with_inbox.on_job_event(inbox_id, Event::Finished(Ok(Outcome::InboxStopped)), 3.1);
        assert!(fin_fx.iter().any(|e| matches!(e, Effect::CloseWindow)));

        // 3. Running transfer -> opens QuitConfirm; confirming stops job and respects 5s timeout.
        let mut busy = ready_state();
        busy.open_send_picker(PathBuf::from("/tmp/a.txt"));
        busy.confirm_send_with_code();
        let job_id = busy.transfers[0].id;
        let (close_now, _) = busy.on_close_requested(10.0);
        assert!(!close_now);
        assert_eq!(
            busy.modal,
            Some(Modal::QuitConfirm {
                active: ActiveOperations {
                    transfers: 1,
                    ..ActiveOperations::default()
                }
            })
        );

        // Cancel keeps app open.
        assert!(busy.answer_quit(false, 10.5).is_empty());
        assert!(!busy.quitting);
        assert!(busy.modal.is_none());

        // Re-request close, confirm quit -> StopJob + ScheduleQuitTimeout, then 5s deadline closes.
        let (close_now, _) = busy.on_close_requested(11.0);
        assert!(!close_now);
        let quit_fx = busy.answer_quit(true, 11.0);
        assert!(busy.quitting);
        assert!(
            quit_fx
                .iter()
                .any(|e| matches!(e, Effect::StopJob(id) if *id == job_id))
        );
        assert!(
            quit_fx
                .iter()
                .any(|e| matches!(e, Effect::ScheduleQuitTimeout))
        );

        // Before 5 seconds: does not force-close.
        let (_, early_fx) = busy.on_clock_tick(15.9);
        assert!(!early_fx.iter().any(|e| matches!(e, Effect::CloseWindow)));

        // At 5 seconds: force-closes via Effect::CloseWindow.
        let (_, deadline_fx) = busy.on_clock_tick(16.0);
        assert!(deadline_fx.iter().any(|e| matches!(e, Effect::CloseWindow)));

        // While quitting, no new jobs or modals may be started (including late dialog callbacks).
        assert!(busy.open_receive_code().is_empty());
        assert!(busy.open_pair_modal().is_empty());
        assert!(busy.on_paths_dropped(&[PathBuf::from("/tmp/x")]).is_empty());
        assert!(
            busy.on_folder_chosen(FolderPurpose::InboxDestination, PathBuf::from("/tmp/inbox"),)
                .is_empty()
        );
    }

    #[test]
    fn phase5_edge_cases_taken_rename_stale_callbacks_and_queued_inbox_waiter() {
        let mut state = ready_state();
        state.peers.push(Peer {
            name: "desktop".into(),
            short_key: "deadbeef".into(),
            announced: "desktop".into(),
            paired_date: "2026-12-05".into(),
        });

        // 1. Renaming a peer to an already-taken local name shows the specific taken message.
        state.open_rename_peer("nas".into());
        let dup_fx = state.submit_rename("desktop");
        assert!(
            !dup_fx
                .iter()
                .any(|e| matches!(e, Effect::RenamePeer { .. }))
        );
        assert!(matches!(
            &state.modal,
            Some(Modal::RenamePeer { error: Some(err), saving: false, .. })
                if err.contains("desktop") && err.contains("deadbeef")
        ));

        // 2. Stale async rename/remove callbacks do not clobber a different open modal.
        let valid_fx = state.submit_rename("nas-2");
        assert!(
            valid_fx
                .iter()
                .any(|e| matches!(e, Effect::RenamePeer { .. }))
        );
        state.close_modal();
        state.open_rename_peer("desktop".into());
        let stale_fx = state.on_peer_renamed("nas".into(), "nas-2".into(), Ok(()));
        assert!(
            !stale_fx
                .iter()
                .any(|e| matches!(e, Effect::ClearRenameInput)),
            "stale rename completion must not clear another modal's input"
        );
        assert!(matches!(
            &state.modal,
            Some(Modal::RenamePeer { old_name, .. }) if old_name == "desktop"
        ));

        state.close_modal();
        state.open_remove_peer("nas".into());
        state.answer_remove_peer(true);
        state.close_modal();
        state.open_remove_peer("desktop".into());
        let _ = state.on_peer_removed(
            "nas".into(),
            Err(Failure {
                kind: FailureKind::Other,
                details: "failed".into(),
            }),
        );
        assert!(matches!(
            &state.modal,
            Some(Modal::RemovePeer { name, error: None, .. }) if name == "desktop"
        ));
        state.close_modal();

        // 3. Queued IncomingStatus::Waiting does not clobber active InboxStatus::Receiving,
        //    and IncomingStatus::Failed keeps raw CLI details out of the main message.
        let start_fx =
            state.on_folder_chosen(FolderPurpose::InboxDestination, PathBuf::from("/tmp/in"));
        let inbox_id = start_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob { id, .. } => Some(*id),
                _ => None,
            })
            .unwrap();
        state.on_job_event(inbox_id, Event::Step(Step::WaitingForPeer), 1.0);
        state.on_job_event(
            inbox_id,
            Event::Incoming(Incoming {
                id: 1,
                peer: "nas".into(),
                name: "first.bin".into(),
                bytes: 4096,
                status: IncomingStatus::Receiving {
                    done: 1024,
                    total: 4096,
                },
            }),
            2.0,
        );
        state.on_job_event(
            inbox_id,
            Event::Incoming(Incoming {
                id: 2,
                peer: "desktop".into(),
                name: "second.bin".into(),
                bytes: 2048,
                status: IncomingStatus::Waiting,
            }),
            2.5,
        );
        assert!(matches!(
            &state.inbox.status,
            InboxStatus::Receiving { incoming_id: 1, peer, name, .. }
                if peer == "nas" && name == "first.bin"
        ));
        state.on_job_event(
            inbox_id,
            Event::Incoming(Incoming {
                id: 2,
                peer: "desktop".into(),
                name: "second.bin".into(),
                bytes: 2048,
                status: IncomingStatus::Failed("exceeds --max-bytes limit".into()),
            }),
            3.0,
        );
        // Active transfer #1 is still tracked as Receiving in inbox status!
        assert!(matches!(
            &state.inbox.status,
            InboxStatus::Receiving { incoming_id: 1, .. }
        ));
        // Failed transfer #2 keeps raw `--max-bytes` out of main message and puts it in details.
        let failed = state
            .transfers
            .iter()
            .find(|t| matches!(t.kind, TransferKind::InboxIncoming { incoming_id: 2, .. }))
            .unwrap();
        match &failed.status {
            TransferStatus::Failed { notice, .. } => {
                assert!(!notice.message.contains("--max-bytes"));
                assert!(notice.details.contains("--max-bytes"));
                assert_eq!(notice.action, Some(ErrorAction::CopyDetails));
            }
            other => panic!("expected Failed, got {other:?}"),
        }
    }

    #[test]
    fn diagnostics_relay_ping_bench_and_silent_quit_shutdown() {
        let mut state = ready_state();
        assert_eq!(state.tab, MainTab::Chat);
        state.select_tab(MainTab::Diagnostics);
        assert_eq!(state.tab, MainTab::Diagnostics);
        assert_eq!(state.diagnostics.selected_peer.as_deref(), Some("nas"));

        // 1. RelayCheck starts and completes with sanitized relay URL.
        let relay_fx = state.start_relay_check();
        let relay_id = relay_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob {
                    id,
                    request: Request::RelayCheck,
                } => Some(*id),
                _ => None,
            })
            .unwrap();
        state.on_job_event(
            relay_id,
            Event::Finished(Ok(Outcome::RelayChecked(RelayCheckResult {
                relay: "https://relay.example.com".into(),
                custom: true,
                registration_ms: 15.2,
            }))),
            1.0,
        );
        assert!(matches!(state.diagnostics.relay, RelayCheckState::Done(_)));

        // 2. PingServe + PingConnect lifecycle and samples.
        let pserve_fx = state.toggle_ping_server();
        let pserve_id = pserve_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob {
                    id,
                    request: Request::PingServe,
                } => Some(*id),
                _ => None,
            })
            .unwrap();
        state.on_job_event(pserve_id, Event::Step(Step::WaitingForPeer), 2.0);
        assert_eq!(
            state.diagnostics.ping_server,
            DiagServerStatus::Waiting { job_id: pserve_id }
        );

        let pconn_fx = state.start_ping();
        let pconn_id = pconn_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob {
                    id,
                    request: Request::PingConnect { peer, count: 5 },
                } if peer == "nas" => Some(*id),
                _ => None,
            })
            .unwrap();
        let sample = PingSample {
            seq: 1,
            rtt_ms: 10.5,
            route: "direct".into(),
            carrier: "UDP".into(),
        };
        state.on_job_event(
            pconn_id,
            Event::Diagnostic(DiagnosticEvent::PingSample(sample.clone())),
            2.5,
        );
        state.on_job_event(
            pconn_id,
            Event::Finished(Ok(Outcome::PingDone {
                peer: "nas".into(),
                samples: vec![sample],
            })),
            3.0,
        );
        assert!(matches!(
            state.diagnostics.ping_run,
            PingRunState::Done { .. }
        ));

        // 3. BenchServe + BenchConnect live phase and results.
        let bserve_fx = state.toggle_bench_server();
        let bserve_id = bserve_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob {
                    id,
                    request: Request::BenchServe,
                } => Some(*id),
                _ => None,
            })
            .unwrap();
        state.on_job_event(bserve_id, Event::Step(Step::WaitingForPeer), 3.2);
        state.on_job_event(bserve_id, Event::Step(Step::Transferring), 3.4);
        assert_eq!(
            state.diagnostics.bench_server,
            DiagServerStatus::Busy { job_id: bserve_id }
        );

        // 4. Closing window while only diagnostic servers run stops them silently (no modal) and closes once all finish.
        assert_eq!(state.active_operation_count(), 0);
        assert!(state.has_any_live_job());
        let (close_now, quit_fx) = state.on_close_requested(5.0);
        assert!(!close_now);
        assert!(state.modal.is_none());
        assert!(state.quitting);
        assert!(
            quit_fx
                .iter()
                .any(|e| matches!(e, Effect::StopJob(id) if *id == pserve_id))
        );
        assert!(
            quit_fx
                .iter()
                .any(|e| matches!(e, Effect::StopJob(id) if *id == bserve_id))
        );

        let fx1 = state.on_job_event(pserve_id, Event::Finished(Ok(Outcome::PingStopped)), 5.1);
        assert!(!fx1.iter().any(|e| matches!(e, Effect::CloseWindow)));
        let fx2 = state.on_job_event(bserve_id, Event::Finished(Ok(Outcome::BenchStopped)), 5.2);
        assert!(fx2.iter().any(|e| matches!(e, Effect::CloseWindow)));
    }

    #[test]
    fn chat_session_messages_offers_replace_cleanup_and_quit_confirmation() {
        let mut state = ready_state();
        state.select_tab(MainTab::Chat);
        assert_eq!(state.chat.selected_peer.as_deref(), Some("nas"));

        // Invalid code fails locally before starting any job.
        let bad = state.start_chat_connect_code("not-a-valid-code");
        assert!(state.chat.code_error.is_some());
        assert!(!bad.iter().any(|e| matches!(e, Effect::StartJob { .. })));

        // Start hosting a code chat.
        let start_fx = state.start_chat_serve_code();
        let job_id = start_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob {
                    id,
                    request: Request::ChatServe { peers_only: false },
                } => Some(*id),
                _ => None,
            })
            .expect("chat serve job");
        assert_eq!(state.active_operation_count(), 1);

        let code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
        state.on_job_event(job_id, Event::Code(code.clone()), 10.0);
        assert!(state.has_active_countdown());
        let copy_fx = state.copy_chat_code();
        assert!(copy_fx.iter().any(|e| matches!(e, Effect::CopySecret(_))));

        // Enqueue a confirmation number, then verify ChatEvent::Ready cancels stale number prompts.
        state.questions.push_back(PendingQuestion::Number {
            job_id,
            operation: text::CHAT_OP_LABEL.to_owned(),
            mine: "123 456".into(),
            attempts_left: 3,
            reply: None,
        });
        assert!(matches!(
            state.active_question(),
            Some(PendingQuestion::Number { .. })
        ));

        let ready_fx = state.on_job_event(
            job_id,
            Event::Chat(ChatEvent::Ready {
                admission: ChatAdmission::PairedMachine {
                    peer: "nas\x1b[31m".into(),
                },
            }),
            12.0,
        );
        assert!(state.active_question().is_none());
        assert!(
            ready_fx
                .iter()
                .any(|e| matches!(e, Effect::ClearNumberInput))
        );
        assert!(matches!(
            &state.chat.session,
            ChatSessionState::Active {
                admission: ChatAdmission::PairedMachine { peer },
                ..
            } if peer == "nas\\u{1b}[31m"
        ));

        // Outgoing message + ack + incoming message with ANSI/bidi escaping.
        let send_fx = state.send_chat_message("hello\nworld".into());
        assert!(send_fx.iter().any(|e| matches!(e, Effect::ClearChatDraft)));
        assert!(send_fx.iter().any(|e| matches!(
            e,
            Effect::SendChat {
                id,
                command: ChatCommand::SendText(t)
            } if *id == job_id && t == "hello\nworld"
        )));
        state.on_job_event(
            job_id,
            Event::Chat(ChatEvent::Message {
                seq: 1,
                text: "hello\nworld".into(),
                incoming: false,
            }),
            13.0,
        );
        state.on_job_event(
            job_id,
            Event::Chat(ChatEvent::MessageAcked { seq: 1 }),
            13.5,
        );
        state.on_job_event(
            job_id,
            Event::Chat(ChatEvent::Message {
                seq: 1,
                text: "hi\x1b[2J\u{202e}\nline2".into(),
                incoming: true,
            }),
            14.0,
        );

        // Incoming offer + Replace prompt cancelled cleanly when peer withdraws the offer.
        state.on_job_event(
            job_id,
            Event::Chat(ChatEvent::Offer(iroh_toolbox::app::ChatOffer {
                id: 7,
                outgoing: false,
                name: "report.pdf".into(),
                bytes: 2048,
                files: 1,
            })),
            15.0,
        );
        state.questions.push_back(PendingQuestion::Replace {
            job_id,
            operation: text::CHAT_OP_LABEL.to_owned(),
            folder: "/tmp/out".into(),
            replaced: vec!["report.pdf".into()],
            merged: Vec::new(),
            reply: None,
        });
        assert!(matches!(
            state.active_question(),
            Some(PendingQuestion::Replace { .. })
        ));
        state.on_job_event(
            job_id,
            Event::Chat(ChatEvent::OfferStatus {
                id: 7,
                outgoing: false,
                status: ChatOfferStatus::Withdrawn,
            }),
            17.0,
        );
        assert!(state.active_question().is_none());

        // Closing the window while chat is active requires QuitConfirm modal (not silent close).
        let (close_now, _) = state.on_close_requested(20.0);
        assert!(!close_now);
        assert_eq!(
            state.modal,
            Some(Modal::QuitConfirm {
                active: ActiveOperations {
                    chat: true,
                    ..ActiveOperations::default()
                }
            })
        );
        let quit_fx = state.answer_quit(true, 20.5);
        assert!(
            quit_fx
                .iter()
                .any(|e| matches!(e, Effect::StopJob(id) if *id == job_id))
        );
        let done_fx = state.on_job_event(
            job_id,
            Event::Finished(Ok(Outcome::ChatEnded {
                peer_left: false,
                undelivered: 0,
            })),
            21.0,
        );
        assert!(done_fx.iter().any(|e| matches!(e, Effect::CloseWindow)));
    }

    #[test]
    fn peer_sharing_offer_and_fetch_flows() {
        let mut state = ready_state();
        state.open_send_picker(PathBuf::from("/tmp/bundle.tar"));
        let share_fx = state.confirm_offer_to_peers(true);
        let offer_id = share_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob {
                    id,
                    request: Request::OfferToPeers { share: true, .. },
                } => Some(*id),
                _ => None,
            })
            .expect("offer job");
        assert_eq!(state.active_operation_count(), 1);
        state.on_job_event(offer_id, Event::Step(Step::WaitingForPeer), 2.0);
        state.on_job_event(
            offer_id,
            Event::Finished(Ok(Outcome::OfferedToPeer {
                peer: None,
                name: "bundle.tar".into(),
                files: 1,
                bytes: 4096,
                identical: false,
                share: true,
            })),
            3.0,
        );
        assert!(matches!(
            state.transfers[0].status,
            TransferStatus::Done(TransferOutcome::OfferedToPeer { share: true, .. })
        ));

        // Opening Fetch and changing the folder do not start a transfer.
        let ask_fx = state.open_fetch(Some("nas".into()));
        assert!(!ask_fx.iter().any(|e| matches!(e, Effect::StartJob { .. })));
        assert_eq!(state.files.mode, FileMode::Fetch);
        state.on_folder_chosen(
            FolderPurpose::ReceiveDestination,
            PathBuf::from("/tmp/downloads"),
        );
        let fetch_fx = state.confirm_fetch();
        let fetch_id = fetch_fx
            .iter()
            .find_map(|e| match e {
                Effect::StartJob {
                    id,
                    request: Request::ReceiveFromPeer { peer, .. },
                } if peer == "nas" => Some(*id),
                _ => None,
            })
            .expect("fetch job");
        state.on_job_event(
            fetch_id,
            Event::Finished(Ok(Outcome::ReceivedFromPeer {
                peer: "nas".into(),
                names: vec!["notes.pdf".into()],
                folder: PathBuf::from("/tmp/downloads"),
                path: PathBuf::from("/tmp/downloads/notes.pdf"),
                files: 1,
                bytes: 2048,
                identical: false,
            })),
            4.0,
        );
        let reveal_fx = state.reveal_transfer(fetch_id);
        assert!(reveal_fx.iter().any(|e| matches!(
            e,
            Effect::RevealPath(p) if p == Path::new("/tmp/downloads/notes.pdf")
        )));
    }

    fn failure(kind: FailureKind) -> Event {
        Event::Finished(Err(Failure {
            kind,
            details: "details".into(),
        }))
    }

    fn number_question(state: &mut AppState, job_id: JobId) {
        state.questions.push_back(PendingQuestion::Number {
            job_id,
            operation: "Pairing".into(),
            mine: "123 456".into(),
            attempts_left: 3,
            reply: None,
        });
    }

    fn has_scroll(effects: &[Effect], key: &str) -> bool {
        effects
            .iter()
            .any(|e| matches!(e, Effect::ScrollTo(k) if k == key))
    }

    #[test]
    fn own_number_stays_until_the_check_moves_on() {
        for next in [
            Event::Step(Step::Connecting),
            failure(FailureKind::NumberRefused),
        ] {
            let mut state = ready_state();
            state.start_pair_job(None);
            let id = state.transfers[0].id;
            number_question(&mut state, id);

            // An incomplete number is not submitted, so it costs no attempt.
            for incomplete in ["", "12345", "1234567", "12345a"] {
                assert!(state.submit_number(incomplete).is_empty());
            }
            assert_eq!(state.questions.len(), 1);

            state.submit_number(" 654 321 ");
            assert!(state.questions.is_empty());
            assert_eq!(state.own_numbers.len(), 1);
            assert_eq!(state.own_numbers[0].mine, "123 456");

            state.on_job_event(id, next, 1.0);
            assert!(state.own_numbers.is_empty());
        }

        // Stopping the job removes it too.
        let mut state = ready_state();
        state.start_pair_job(None);
        let id = state.transfers[0].id;
        number_question(&mut state, id);
        state.submit_number("654321");
        state.stop_transfer(id);
        assert!(state.own_numbers.is_empty());
    }

    #[test]
    fn starting_a_pairing_from_another_tab_shows_its_code() {
        let mut state = ready_state();
        state.select_tab(MainTab::Diagnostics);
        let effects = state.start_pair_job(None);
        let id = state.transfers[0].id;
        assert!(state.transfers_open);
        assert_eq!(state.tab, MainTab::Diagnostics);
        assert!(has_scroll(&effects, &format!("transfer-{id}")));

        let code =
            Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").expect("valid code");
        let effects = state.on_job_event(id, Event::Code(code.clone()), 1.0);
        assert!(has_scroll(&effects, &format!("transfer-{id}")));

        // The view is left alone once the user has gone to another tab.
        state.select_tab(MainTab::Chat);
        let effects = state.on_job_event(id, Event::Code(code), 2.0);
        assert!(!has_scroll(&effects, &format!("transfer-{id}")));
        assert_eq!(state.tab, MainTab::Chat);
    }

    #[test]
    fn staying_after_a_quit_request_returns_to_the_question() {
        let mut state = ready_state();
        state.start_pair_job(None);
        let id = state.transfers[0].id;
        number_question(&mut state, id);
        state.on_close_requested(1.0);
        assert_eq!(
            state.modal,
            Some(Modal::QuitConfirm {
                active: ActiveOperations {
                    pairings: 1,
                    ..ActiveOperations::default()
                }
            })
        );
        let effects = state.answer_quit(false, 2.0);
        assert!(state.modal.is_none());
        assert_eq!(state.questions.len(), 1);
        assert!(effects.iter().any(|e| matches!(e, Effect::Focus(_))));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::ClearNumberInput))
        );
    }

    #[test]
    fn no_answer_gives_the_typed_words_back() {
        let words = "abacus-abdomen-abdominal-abide-abiding-ability";
        let folder = PathBuf::from("/tmp/out");

        let mut state = ready_state();
        state.open_receive_code();
        state.on_folder_chosen(FolderPurpose::ReceiveDestination, folder.clone());
        state.submit_receive_code(words);
        let id = state.transfers[0].id;
        state.on_job_event(id, failure(FailureKind::NoAnswer), 1.0);
        let effects = state.trigger_transfer_action(id, ErrorAction::TryAgain);
        assert!(state.transfers.is_empty());
        assert_eq!(state.files.mode, FileMode::Receive);
        assert_eq!(state.files.folder, Some(folder));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::SetReceiveInput(c) if c.as_str() == words))
        );

        let mut state = ready_state();
        state.submit_pair_code(words);
        let id = state.transfers[0].id;
        state.on_job_event(id, failure(FailureKind::NoAnswer), 1.0);
        let effects = state.trigger_transfer_action(id, ErrorAction::TryAgain);
        assert!(matches!(
            state.modal,
            Some(Modal::Pair {
                mode: PairMode::TypeCode,
                ..
            })
        ));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::SetCodeInput(c) if c.as_str() == words))
        );

        // A code that can no longer work is not kept.
        for kind in [
            FailureKind::CodeExpired,
            FailureKind::CodeMismatch,
            FailureKind::OtherStopped,
            FailureKind::PairingInterrupted,
        ] {
            let mut state = ready_state();
            state.submit_pair_code(words);
            let id = state.transfers[0].id;
            state.on_job_event(id, failure(kind), 1.0);
            assert!(matches!(
                state.transfers[0].kind,
                TransferKind::Pair {
                    typed_code: None,
                    ..
                }
            ));
        }
    }

    #[test]
    fn a_used_code_is_never_offered_again_after_a_failed_reception() {
        for kind in [
            FailureKind::DestinationCodeUsed,
            FailureKind::SenderStopped,
            FailureKind::TimedOut { kept: None },
        ] {
            let mut state = ready_state();
            state.files.folder = Some(PathBuf::from("/tmp/out"));
            state.submit_receive_code("abacus abdomen abdominal abide abiding ability");
            let id = state.transfers[0].id;
            state.on_job_event(id, failure(kind.clone()), 1.0);
            let TransferStatus::Failed { notice, .. } = &state.transfers[0].status else {
                panic!("{kind:?} is a failure");
            };
            let action = notice.action.unwrap();
            assert_ne!(action, ErrorAction::ChangeFolder);
            // The form opens for a new code; nothing starts with the old one.
            let effects = state.trigger_transfer_action(id, action);
            assert!(
                !effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::StartJob { .. })),
                "{kind:?}"
            );
            assert!(
                effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::ClearReceiveInput)),
                "{kind:?}"
            );
            assert!(state.transfers.is_empty());
            assert_eq!(state.files.folder, Some(PathBuf::from("/tmp/out")));
        }

        // A timed-out reception that kept data can still be resumed.
        let mut state = ready_state();
        state.files.folder = Some(PathBuf::from("/tmp/out"));
        state.submit_receive_code("abacus abdomen abdominal abide abiding ability");
        let id = state.transfers[0].id;
        let kept = Some(42);
        state.on_job_event(id, failure(FailureKind::TimedOut { kept }), 1.0);
        assert!(state.transfers[0].can_resume());
    }

    #[test]
    fn alias_changes_block_old_transfers_and_clear_diagnostic_results() {
        let mut state = ready_state();
        state.start_send_to_peer(PathBuf::from("/tmp/item"), "item".into(), "nas".into());
        let send = state.transfers[0].id;
        state.on_job_event(send, failure(FailureKind::Offline), 1.0);
        let fetch = |state: &mut AppState, path: &str| {
            state.start_receive_from_peer("nas".into(), PathBuf::from(path));
            let id = state.transfers[0].id;
            state.on_job_event(id, failure(FailureKind::Lost { kept: Some(42) }), 1.0);
            id
        };
        let old_fetch = fetch(&mut state, "/tmp/out");
        state.start_ping();
        let PingRunState::Running { job_id, .. } = state.diagnostics.ping_run else {
            panic!("start ping");
        };
        state.diagnostics.bench_run = BenchRunState::Done {
            peer: "nas".into(),
            results: Vec::new(),
        };
        let mut replacement = state.peers.clone();
        replacement[0].short_key = "beefabcd".into();
        state.on_peers_refreshed(replacement);
        assert!(matches!(state.diagnostics.bench_run, BenchRunState::Idle));
        assert!(matches!(
            state.diagnostics.ping_run,
            PingRunState::Running { .. }
        ));
        state.on_job_event(
            job_id,
            Event::Finished(Ok(Outcome::PingDone {
                peer: "nas".into(),
                samples: Vec::new(),
            })),
            2.0,
        );
        assert!(matches!(state.diagnostics.ping_run, PingRunState::Idle));

        assert!(
            !state
                .trigger_transfer_action(send, ErrorAction::SendAgain)
                .iter()
                .any(|e| matches!(e, Effect::StartJob { .. }))
        );
        assert!(
            !state
                .resume_transfer(old_fetch)
                .iter()
                .any(|e| matches!(e, Effect::StartJob { .. }))
        );
        let new_fetch = fetch(&mut state, "/tmp/out");
        let other_folder = fetch(&mut state, "/tmp/elsewhere");
        state.open_discard_transfer(old_fetch);
        assert_eq!(state.modal, Some(Modal::DiscardTransfer { id: old_fetch }));
        let effects = state.confirm_discard_transfer();
        assert!(
            matches!(effects.as_slice(), [Effect::DiscardFetch { peer, folder, .. }] if peer == "nas" && folder == Path::new("/tmp/out"))
        );
        state.on_discard_finished(old_fetch, Ok(()));
        for id in [old_fetch, new_fetch] {
            let row = state.transfers.iter().find(|row| row.id == id).unwrap();
            assert!(!row.can_resume());
            assert_eq!(row.info_note.as_deref(), Some(text::DISCARDED_NOTE));
        }
        assert!(
            state
                .transfers
                .iter()
                .find(|row| row.id == other_folder)
                .unwrap()
                .can_resume()
        );
    }

    #[test]
    fn kept_data_of_a_fetch_is_resumed_or_discarded() {
        let start = || {
            let mut state = ready_state();
            state.start_receive_from_peer("nas".into(), PathBuf::from("/tmp/out"));
            let id = state.transfers[0].id;
            state.on_job_event(id, failure(FailureKind::Lost { kept: Some(42) }), 1.0);
            assert!(state.transfers[0].can_resume());
            (state, id)
        };

        let (mut state, id) = start();
        let effects = state.resume_transfer(id);
        assert!(effects.iter().any(|e| matches!(
            e,
            Effect::StartJob { request: Request::ReceiveFromPeer { peer, folder }, .. }
                if peer == "nas" && *folder == *"/tmp/out"
        )));
        assert_eq!(state.transfers.len(), 1);

        let (mut state, id) = start();
        let effects = state.discard_transfer(id);
        assert!(effects.iter().any(|e| matches!(
            e,
            Effect::DiscardFetch { peer, folder, .. }
                if peer == "nas" && *folder == *"/tmp/out"
        )));
        state.on_discard_finished(id, Ok(()));
        assert!(!state.transfers[0].can_resume());
    }

    #[test]
    fn a_lost_connection_is_announced_once_until_it_returns() {
        let mut state = ready_state();
        state.start_send_to_peer(PathBuf::from("/tmp/a"), "a".into(), "nas".into());
        let id = state.transfers[0].id;
        let mut announced = |step| {
            state
                .on_job_event(id, Event::Step(step), 1.0)
                .iter()
                .any(|e| matches!(e, Effect::Announce(m) if m == text::STEP_RECONNECTING))
        };
        assert!(!announced(Step::Transferring));
        assert!(announced(Step::Reconnecting));
        assert!(!announced(Step::Reconnecting));
        assert!(!announced(Step::Transferring));
        assert!(announced(Step::Reconnecting));
    }

    #[test]
    fn only_one_item_is_shared_at_a_time() {
        let mut state = ready_state();
        state.open_send_picker(PathBuf::from("/tmp/a"));
        state.confirm_offer_to_peers(false);
        assert!(state.has_active_offer());
        state.open_send_picker(PathBuf::from("/tmp/b"));
        let effects = state.confirm_offer_to_peers(true);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartJob { .. })));
        assert_eq!(state.transfers.len(), 1);
        assert_eq!(state.status_banner.as_deref(), Some(text::SEND_OFFER_BUSY));
    }

    #[test]
    fn dialog_errors_and_a_cancelled_startup_passphrase_are_explained() {
        let mut state = ready_state();
        state.on_dialog_failed(false);
        assert_eq!(
            state.status_banner.as_deref(),
            Some(text::FILE_DIALOG_FAILED)
        );
        state.open_receive_code();
        state.on_dialog_failed(true);
        assert_eq!(
            state.files.folder_error.as_deref(),
            Some(text::FOLDER_DIALOG_FAILED)
        );

        let mut state = AppState::new();
        let generation = state.begin_initial_load().unwrap();
        state.on_load_failed(
            generation,
            Failure {
                kind: FailureKind::Stopped { kept: None },
                details: String::new(),
            },
        );
        let LoadState::Failed(notice) = &state.load else {
            panic!("the startup must have failed");
        };
        assert_eq!(notice.message, text::ERR_KEY_LOCKED);
        assert_eq!(notice.action, Some(ErrorAction::TryAgain));
    }

    #[test]
    fn chat_counts_unread_messages_and_keeps_a_refused_draft() {
        let mut state = ready_state();
        state.start_chat_serve_code();
        let id = state.chat.job_id().unwrap();

        // The code ends, and paired machines may still join.
        state.on_job_event(
            id,
            Event::Warning(Warning::CodeEnded { expired: true }),
            1.0,
        );
        assert!(matches!(
            &state.chat.session,
            ChatSessionState::Starting { code: None, info_note: Some(note), .. }
                if note == text::CHAT_CODE_EXPIRED_NOTE
        ));

        state.on_job_event(
            id,
            Event::Chat(ChatEvent::Ready {
                admission: ChatAdmission::PairedMachine { peer: "nas".into() },
            }),
            2.0,
        );
        let message = |seq| {
            Event::Chat(ChatEvent::Message {
                seq,
                text: "hello".into(),
                incoming: true,
            })
        };
        state.select_tab(MainTab::Chat);
        state.on_job_event(id, message(1), 3.0);
        assert_eq!(state.chat.unread, 0);
        state.select_tab(MainTab::Files);
        let effects = state.on_job_event(id, message(2), 4.0);
        assert_eq!(state.chat.unread, 1);
        assert!(effects.iter().any(|e| matches!(e, Effect::Announce(_))));
        state.select_tab(MainTab::Chat);
        assert_eq!(state.chat.unread, 0);

        let effects = state.send_chat_message("x".repeat(app::CHAT_TEXT_LIMIT + 1));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::ClearChatDraft | Effect::SendChat { .. }))
        );
        assert!(matches!(
            &state.chat.session,
            ChatSessionState::Active {
                notice: Some(_),
                ..
            }
        ));
        // The draft is cleared only after the message has left.
        let effects = state.send_chat_message("hello".into());
        assert!(matches!(
            effects.as_slice(),
            [Effect::SendChat { .. }, Effect::ClearChatDraft]
        ));
    }

    #[test]
    fn a_failed_chat_can_be_started_again() {
        let mut state = ready_state();
        state.select_chat_peer("nas".into());
        state.start_chat_connect_peer();
        let id = state.chat.job_id().unwrap();
        state.on_job_event(
            id,
            failure(FailureKind::PeerUnavailable { peer: "nas".into() }),
            1.0,
        );
        assert!(state.chat.can_retry());
        let effects = state.retry_chat();
        assert!(effects.iter().any(|e| matches!(e, Effect::StartJob { .. })));

        let mut state = ready_state();
        state.start_chat_connect_code("abacus-abdomen-abdominal-abide-abiding-ability");
        let id = state.chat.job_id().unwrap();
        let effects = state.on_job_event(id, failure(FailureKind::NoAnswer), 1.0);
        assert!(!state.chat.can_retry());
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::SetChatCodeInput(_)))
        );

        // Cancelling forgets the typed code.
        state.start_chat_connect_code("abacus-abdomen-abdominal-abide-abiding-ability");
        let id = state.chat.job_id().unwrap();
        assert!(state.chat.typed_code.is_some());
        state.stop_or_leave_chat();
        state.on_job_event(id, failure(FailureKind::Stopped { kept: None }), 2.0);
        assert!(state.chat.typed_code.is_none());
    }
}
