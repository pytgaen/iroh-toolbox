//! Desktop window for everyday iroh-toolbox pairing and file transfers.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod errors;
mod settings;
mod state;
mod text;
mod view;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh_toolbox::app::{self, Code, Event, Job, Request, Toolbox};
use rune::{
    App, AppHandle, AppSpec, CloseResponse, ColorScheme, FileDialogOptions, LiveRegion,
    QuitResponse, TextEdit, Tx,
};
use tokio::runtime::Runtime as TokioRuntime;

use crate::settings::GuiSettings;
use crate::state::{AppState, Effect, FolderPurpose, JobId};
use crate::view::ViewInputs;

const DEFAULT_WINDOW_SIZE: (f32, f32) = (720.0, 560.0);
const MIN_WINDOW_SIZE: (f32, f32) = (480.0, 420.0);
const SECRET_CLIPBOARD_CLEAR_AFTER: Duration = Duration::from_secs(120);

#[derive(Default)]
struct SettingsSaveQueue {
    pending: Option<(PathBuf, GuiSettings)>,
    running: bool,
}

struct Backend {
    runtime: Arc<TokioRuntime>,
    config: Option<PathBuf>,
    toolbox: Option<Toolbox>,
    settings_path: Option<PathBuf>,
    settings_saves: Arc<Mutex<SettingsSaveQueue>>,
    jobs: HashMap<JobId, Job>,
    handle: AppHandle<GuiApp>,
}

/// Top-level Rune application state pairing pure [`AppState`] with Rune input buffers and backend wiring.
pub struct GuiApp {
    pub state: AppState,
    pub inputs: ViewInputs,
    backend: Option<Backend>,
}

impl GuiApp {
    fn new(backend: Option<Backend>) -> Self {
        Self {
            state: AppState::new(),
            inputs: ViewInputs::default(),
            backend,
        }
    }

    /// Executes [`Effect`]s emitted by pure state transitions.
    pub fn dispatch(&mut self, effects: Vec<Effect>, tx: &mut Tx) {
        for effect in effects {
            match effect {
                Effect::ReloadInitial(generation) => self.spawn_initial_load(generation),
                Effect::RefreshPeers => self.spawn_refresh_peers(),
                Effect::StartJob { id, request } => self.start_backend_job(id, request),
                Effect::StopJob(id) => self.stop_backend_job(id),
                Effect::SendChat { id, command } => {
                    let is_text = matches!(command, app::ChatCommand::SendText(_));
                    let sent = match &self.backend {
                        Some(backend) => backend
                            .jobs
                            .get(&id)
                            .is_some_and(|job| job.send_chat(command)),
                        None => true,
                    };
                    if !sent && is_text {
                        let fx = self.state.on_chat_send_failed();
                        self.dispatch(fx, tx);
                        // What follows only applies to a message that left the composer.
                        return;
                    }
                }
                Effect::DiscardPartial { id, code, folder } => {
                    self.spawn_discard_partial(id, code, folder);
                }
                Effect::DiscardFetch { id, peer, folder } => {
                    self.spawn_discard_fetch(id, peer, folder);
                }
                Effect::SaveSettings(settings) => self.spawn_save_settings(settings),
                Effect::RenameMachine(new_name) => self.spawn_rename_machine(new_name),
                Effect::RenamePeer { old, new } => self.spawn_rename_peer(old, new),
                Effect::RemovePeer(name) => self.spawn_remove_peer(name),
                Effect::OpenFileDialog { purpose } => {
                    let options = FileDialogOptions {
                        title: text::CHOOSE_FILE.into(),
                        ..Default::default()
                    };
                    tx.open_file(options, move |app: &mut GuiApp, result, tx| {
                        let fx = match result {
                            Ok(Some(path)) => app.state.on_file_chosen(purpose.clone(), path),
                            Ok(None) => return,
                            Err(_) => app.state.on_dialog_failed(false),
                        };
                        app.dispatch(fx, tx);
                    });
                }
                Effect::OpenFolderDialog { purpose, directory } => {
                    let title = match &purpose {
                        FolderPurpose::SendFolder | FolderPurpose::ChatOffer(_) => {
                            text::CHOOSE_FOLDER
                        }
                        FolderPurpose::ReceiveDestination
                        | FolderPurpose::ChangeFailureDestination(_)
                        | FolderPurpose::InboxDestination
                        | FolderPurpose::ChangeInboxFolder
                        | FolderPurpose::ChatAcceptOffer { .. } => text::DESTINATION_LABEL,
                    };
                    let options = FileDialogOptions {
                        title: title.into(),
                        directory,
                        ..Default::default()
                    };
                    tx.open_folder(options, move |app: &mut GuiApp, result, tx| {
                        let fx = match result {
                            Ok(Some(folder)) => app.state.on_folder_chosen(purpose.clone(), folder),
                            Ok(None) => return,
                            Err(_) => app.state.on_dialog_failed(true),
                        };
                        app.dispatch(fx, tx);
                    });
                }
                Effect::CopyText(value) => tx.copy(value),
                Effect::CopySecret(code) => {
                    let _ = tx.copy_secret(code.as_str(), SECRET_CLIPBOARD_CLEAR_AFTER);
                }
                Effect::RevealPath(path) => {
                    if tx.reveal_path(&path).is_err() {
                        let fx = self.state.on_reveal_failed();
                        self.dispatch(fx, tx);
                    }
                }
                Effect::Announce(message) => tx.announce(message, LiveRegion::Polite),
                Effect::Focus(key) => tx.focus_when_shown(key, true),
                Effect::ScrollTo(key) => tx.scroll_into_view(key),
                Effect::ScheduleCountdownTick => tx.wake_after(Duration::from_secs(1)),
                Effect::ScheduleQuitTimeout => tx.wake_after(Duration::from_millis(250)),
                Effect::CloseWindow => tx.close_window(),
                Effect::ClearPassphraseInput => self.inputs.passphrase.clear_and_hide(),
                Effect::ClearReceiveInput => wipe_text_edit(&mut self.inputs.receive_code),
                Effect::SetReceiveInput(code) => {
                    wipe_text_edit(&mut self.inputs.receive_code);
                    self.inputs.receive_code = TextEdit::new(code.as_str());
                }
                Effect::ClearCodeInput => wipe_text_edit(&mut self.inputs.code),
                Effect::SetCodeInput(code) => {
                    wipe_text_edit(&mut self.inputs.code);
                    self.inputs.code = TextEdit::new(code.as_str());
                }
                Effect::ClearNumberInput => wipe_text_edit(&mut self.inputs.number),
                Effect::ClearNameInput => self.inputs.peer_name = TextEdit::default(),
                Effect::SetRenameInput(value) => self.inputs.rename = TextEdit::new(value),
                Effect::ClearRenameInput => self.inputs.rename = TextEdit::default(),
                Effect::ClearChatCodeInput => wipe_text_edit(&mut self.inputs.chat_code),
                Effect::SetChatCodeInput(code) => {
                    wipe_text_edit(&mut self.inputs.chat_code);
                    self.inputs.chat_code = TextEdit::new(code.as_str());
                }
                Effect::ClearChatDraft => self.inputs.chat_draft = TextEdit::default(),
            }
        }
    }

    pub fn navigate(&mut self, tab: state::MainTab, tx: &mut Tx) {
        if self.state.tab != tab {
            match self.state.tab {
                state::MainTab::Chat => {
                    wipe_text_edit(&mut self.inputs.chat_code);
                    self.state.clear_chat_code_error();
                    self.state.chat.joining = false;
                }
                state::MainTab::Files => {
                    wipe_text_edit(&mut self.inputs.receive_code);
                    self.state.files.code_error = None;
                }
                _ => {}
            }
        }
        self.state.select_tab(tab);
        tx.scroll_to("main-scroll", 0.0, 0.0);
    }

    pub fn close_chat_join(&mut self, tx: &mut Tx) {
        self.state.chat.joining = false;
        self.state.clear_chat_code_error();
        wipe_text_edit(&mut self.inputs.chat_code);
        tx.scroll_to("main-scroll", 0.0, 0.0);
        tx.focus_when_shown("chat-open-join", true);
    }

    pub fn return_to_receive(&mut self, tx: &mut Tx) {
        let effects = self.state.select_file_mode(state::FileMode::Receive);
        self.dispatch(effects, tx);
        tx.scroll_to("main-scroll", 0.0, 0.0);
        tx.focus_when_shown("mode-receive", true);
    }

    pub fn go_back(&mut self, tx: &mut Tx) -> bool {
        if self.state.modal.is_some() || self.state.active_question().is_some() {
            return false;
        }
        if self.state.transfers_open {
            self.state.toggle_transfers();
            tx.scroll_to("main-scroll", 0.0, 0.0);
            tx.focus_when_shown("transfer-bar", true);
        } else if self.state.tab == state::MainTab::Chat
            && self.state.chat.joining
            && !self.state.chat.has_live_job()
        {
            self.close_chat_join(tx);
        } else if self.state.tab == state::MainTab::Files
            && self.state.files.mode == state::FileMode::Fetch
        {
            self.return_to_receive(tx);
        } else {
            return false;
        }
        true
    }

    /// Starts initial loading once when the window becomes ready (skipped for demo scenes).
    fn start_initial_load(&mut self) {
        if let Some(generation) = self.state.begin_initial_load() {
            self.spawn_initial_load(generation);
        }
    }

    /// Moves the typed passphrase out of `SecretInput` into `app::Secret` (`Zeroizing`) and submits it.
    pub fn submit_passphrase(&mut self, tx: &mut Tx) {
        if self.inputs.passphrase.is_empty() {
            return;
        }
        let secret_str = self.inputs.passphrase.take_secret();
        let secret = secret_str.expose_secret(|plain| app::Secret::new(plain.to_owned()));
        drop(secret_str);
        let effects = self.state.submit_passphrase(secret);
        self.dispatch(effects, tx);
    }

    /// Cancels an active passphrase prompt and wipes any typed characters.
    pub fn cancel_passphrase(&mut self, tx: &mut Tx) {
        self.inputs.passphrase.clear_and_hide();
        let effects = self.state.cancel_passphrase();
        self.dispatch(effects, tx);
    }

    /// Validates and submits the code typed in Files → Receive.
    pub fn submit_receive_code(&mut self, tx: &mut Tx) {
        let raw = self.inputs.receive_code.text.clone();
        let effects = self.state.submit_receive_code(&raw);
        self.dispatch(effects, tx);
    }

    /// Validates and submits the code typed in the Pair modal.
    pub fn submit_pair_code(&mut self, tx: &mut Tx) {
        let raw = self.inputs.code.text.clone();
        let effects = self.state.submit_pair_code(&raw);
        self.dispatch(effects, tx);
    }

    /// Submits the confirmation number typed in the Number modal.
    pub fn submit_number(&mut self, tx: &mut Tx) {
        let raw = self.inputs.number.text.clone();
        let effects = self.state.submit_number(&raw);
        self.dispatch(effects, tx);
    }

    /// Cancels the active Number modal and wipes the input buffer.
    pub fn cancel_number(&mut self, tx: &mut Tx) {
        wipe_text_edit(&mut self.inputs.number);
        let effects = self.state.cancel_number();
        self.dispatch(effects, tx);
    }

    /// Validates and submits a local peer name for a `PeerName` conflict dialog.
    pub fn submit_peer_name(&mut self, tx: &mut Tx) {
        let raw = self.inputs.peer_name.text.clone();
        let effects = self.state.submit_peer_name(&raw);
        self.dispatch(effects, tx);
    }

    /// Cancels a `PeerName` conflict dialog.
    pub fn cancel_peer_name(&mut self, tx: &mut Tx) {
        self.inputs.peer_name = TextEdit::default();
        let effects = self.state.cancel_peer_name();
        self.dispatch(effects, tx);
    }

    /// Validates and submits a rename dialog (`RenameMachine` or `RenamePeer`).
    pub fn submit_rename(&mut self, tx: &mut Tx) {
        let raw = self.inputs.rename.text.clone();
        let effects = self.state.submit_rename(&raw);
        self.dispatch(effects, tx);
    }

    /// Validates and joins a chat using the code typed in the Chat tab.
    pub fn submit_chat_code(&mut self, tx: &mut Tx) {
        let raw = self.inputs.chat_code.text.clone();
        let effects = self.state.start_chat_connect_code(&raw);
        self.dispatch(effects, tx);
    }

    /// Sends the current multi-line composer draft in an active chat session.
    pub fn send_chat_draft(&mut self, tx: &mut Tx) {
        let raw = self.inputs.chat_draft.text.clone();
        let effects = self.state.send_chat_message(raw);
        self.dispatch(effects, tx);
    }

    fn start_backend_job(&mut self, id: JobId, request: Request) {
        let Some(backend) = &mut self.backend else {
            return;
        };
        let Some(toolbox) = backend.toolbox.clone() else {
            return;
        };
        let ui = backend.handle.clone();
        let job = toolbox.start(request, move |event| {
            let is_finished = matches!(event, Event::Finished(_));
            ui.update(move |app, tx| {
                if is_finished && let Some(b) = &mut app.backend {
                    b.jobs.remove(&id);
                }
                let now = tx.clock();
                let effects = app.state.on_job_event(id, event, now);
                app.dispatch(effects, tx);
            });
        });
        backend.jobs.insert(id, job);
    }

    fn stop_backend_job(&self, id: JobId) {
        if let Some(backend) = &self.backend
            && let Some(job) = backend.jobs.get(&id)
        {
            job.stop();
        }
    }

    fn spawn_discard_partial(&self, id: JobId, code: Code, folder: PathBuf) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(toolbox) = backend.toolbox.clone() else {
            return;
        };
        let ui = backend.handle.clone();
        backend.runtime.spawn(async move {
            let result = toolbox.discard(&code, &folder).await;
            ui.update(move |app, tx| {
                let effects = app.state.on_discard_finished(id, result);
                app.dispatch(effects, tx);
            });
        });
    }

    fn spawn_discard_fetch(&self, id: JobId, peer: String, folder: PathBuf) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(toolbox) = backend.toolbox.clone() else {
            return;
        };
        let ui = backend.handle.clone();
        backend.runtime.spawn(async move {
            let result = toolbox.discard_fetch(&peer, &folder).await;
            ui.update(move |app, tx| {
                let effects = app.state.on_discard_finished(id, result);
                app.dispatch(effects, tx);
            });
        });
    }

    fn spawn_refresh_peers(&self) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(toolbox) = backend.toolbox.clone() else {
            return;
        };
        let ui = backend.handle.clone();
        backend.runtime.spawn(async move {
            if let Ok(peers) = toolbox.peers().await {
                ui.update(move |app, _| {
                    app.state.on_peers_refreshed(peers);
                });
            }
        });
    }

    fn spawn_rename_machine(&self, new_name: String) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(toolbox) = backend.toolbox.clone() else {
            return;
        };
        let ui = backend.handle.clone();
        backend.runtime.spawn(async move {
            let result = toolbox.rename_machine(new_name.clone()).await;
            ui.update(move |app, tx| {
                let effects = app.state.on_machine_renamed(new_name, result);
                app.dispatch(effects, tx);
            });
        });
    }

    fn spawn_rename_peer(&self, old_name: String, new_name: String) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(toolbox) = backend.toolbox.clone() else {
            return;
        };
        let ui = backend.handle.clone();
        backend.runtime.spawn(async move {
            let result = toolbox
                .rename_peer(old_name.clone(), new_name.clone())
                .await;
            ui.update(move |app, tx| {
                let effects = app.state.on_peer_renamed(old_name, new_name, result);
                app.dispatch(effects, tx);
            });
        });
    }

    fn spawn_remove_peer(&self, name: String) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(toolbox) = backend.toolbox.clone() else {
            return;
        };
        let ui = backend.handle.clone();
        backend.runtime.spawn(async move {
            let result = toolbox.remove_peer(name.clone()).await;
            ui.update(move |app, tx| {
                let effects = app.state.on_peer_removed(name, result);
                app.dispatch(effects, tx);
            });
        });
    }

    fn spawn_save_settings(&self, settings: GuiSettings) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(path) = backend.settings_path.clone() else {
            return;
        };
        let queue = Arc::clone(&backend.settings_saves);
        {
            let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
            guard.pending = Some((path, settings));
            if guard.running {
                return;
            }
            guard.running = true;
        }
        backend.runtime.spawn_blocking(move || {
            loop {
                let next = {
                    let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.pending.take() {
                        Some(item) => item,
                        None => {
                            guard.running = false;
                            break;
                        }
                    }
                };
                settings::save_to(&next.0, &next.1);
            }
        });
    }

    fn spawn_initial_load(&self, generation: u64) {
        let Some(backend) = &self.backend else {
            return;
        };
        let rt_handle = backend.runtime.handle().clone();
        let config = backend.config.clone();
        let existing_toolbox = backend.toolbox.clone();
        let ui = backend.handle.clone();

        backend.runtime.spawn(async move {
            let prompt_ui = ui.clone();
            Toolbox::set_passphrase_handler(move |prompt| {
                prompt_ui.update(move |app, tx| {
                    let effects = app.state.on_passphrase_prompt(generation, prompt);
                    app.dispatch(effects, tx);
                });
            });

            let (loaded_settings, settings_path) =
                tokio::task::spawn_blocking(move || match Toolbox::config_dir() {
                    Ok(dir) => {
                        let path = settings::settings_path(&dir);
                        let loaded = settings::load_from(&path);
                        (loaded, Some(path))
                    }
                    Err(_) => (GuiSettings::default(), None),
                })
                .await
                .unwrap_or_else(|_| (GuiSettings::default(), None));

            let toolbox = match existing_toolbox {
                Some(tb) => tb,
                None => {
                    let open_rt = rt_handle.clone();
                    let opened =
                        tokio::task::spawn_blocking(move || Toolbox::open(config, open_rt)).await;
                    match opened {
                        Ok(Ok(tb)) => {
                            let store = tb.clone();
                            let sp = settings_path.clone();
                            ui.update(move |app, _| {
                                if app.state.load_generation == generation
                                    && let Some(b) = &mut app.backend
                                {
                                    b.toolbox = Some(store);
                                    b.settings_path = sp;
                                }
                            });
                            tb
                        }
                        Ok(Err(failure)) => {
                            ui.update(move |app, tx| {
                                let effects = app.state.on_load_failed(generation, failure);
                                app.dispatch(effects, tx);
                                tx.instant();
                            });
                            return;
                        }
                        Err(_) => {
                            let failure = app::Failure {
                                kind: app::FailureKind::Other,
                                details: "startup task ended unexpectedly".into(),
                            };
                            ui.update(move |app, tx| {
                                let effects = app.state.on_load_failed(generation, failure);
                                app.dispatch(effects, tx);
                                tx.instant();
                            });
                            return;
                        }
                    }
                }
            };

            let machine = loop {
                match toolbox.machine().await {
                    Ok(machine) => break machine,
                    Err(failure) if failure.kind == app::FailureKind::Passphrase => continue,
                    Err(failure) => {
                        ui.update(move |app, tx| {
                            let effects = app.state.on_load_failed(generation, failure);
                            app.dispatch(effects, tx);
                            tx.instant();
                        });
                        return;
                    }
                }
            };

            let peers = match toolbox.peers().await {
                Ok(peers) => peers,
                Err(failure) => {
                    ui.update(move |app, tx| {
                        let effects = app.state.on_load_failed(generation, failure);
                        app.dispatch(effects, tx);
                        tx.instant();
                    });
                    return;
                }
            };

            let saved_size = loaded_settings.window_size;
            ui.update(move |app, tx| {
                let effects = app
                    .state
                    .on_loaded(generation, machine, peers, loaded_settings);
                if let Some([w, h]) = saved_size
                    && ((w - DEFAULT_WINDOW_SIZE.0).abs() > 1.0
                        || (h - DEFAULT_WINDOW_SIZE.1).abs() > 1.0)
                {
                    tx.resize_window_instant((w, h));
                }
                app.dispatch(effects, tx);
                tx.instant();
            });
        });
    }
}

/// Wipes the heap buffer and undo history of a transient `TextEdit` holding a code or number.
fn wipe_text_edit(edit: &mut TextEdit) {
    edit.set_secure(true);
    edit.replace_text(String::new());
    *edit = TextEdit::default();
}

fn poll_app(app: &mut GuiApp, clock: f64, tx: &mut Tx) -> bool {
    let (changed, effects) = app.state.on_clock_tick(clock);
    app.dispatch(effects, tx);
    if app.state.has_active_countdown() {
        tx.wake_after(Duration::from_secs(1));
    }
    if app.state.quitting && app.state.quit_deadline.is_some() {
        tx.wake_after(Duration::from_millis(250));
    }
    changed
}

fn on_close_request(app: &mut GuiApp, tx: &mut Tx) -> CloseResponse {
    let (close_now, effects) = app.state.on_close_requested(tx.clock());
    app.dispatch(effects, tx);
    if close_now {
        CloseResponse::Close
    } else {
        CloseResponse::Defer
    }
}

fn on_quit_request(app: &mut GuiApp, tx: &mut Tx) -> QuitResponse {
    let (close_now, effects) = app.state.on_close_requested(tx.clock());
    app.dispatch(effects, tx);
    if close_now {
        QuitResponse::Quit
    } else {
        QuitResponse::Defer
    }
}

fn on_window_geometry(app: &mut GuiApp, geo: rune::WindowGeometry, tx: &mut Tx) -> bool {
    if !geo.maximized
        && !geo.full_screen
        && geo.physical_size.0 > 0
        && geo.physical_size.1 > 0
        && geo.scale_factor.is_finite()
        && geo.scale_factor > 0.0
    {
        let w = (geo.physical_size.0 as f64 / geo.scale_factor) as f32;
        let h = (geo.physical_size.1 as f64 / geo.scale_factor) as f32;
        let effects = app.state.on_window_resized(w, h);
        app.dispatch(effects, tx);
    }
    false
}

#[derive(Debug, PartialEq, Eq)]
enum CliCommand {
    Help,
    ShortVersion,
    LongVersion,
    /// Renders the demo window into a PNG file without a display, for release checks.
    SelfTest {
        output: String,
    },
    Run {
        config: Option<PathBuf>,
        rune_args: Vec<String>,
    },
}

fn usage_text() -> &'static str {
    "iroh-toolbox-gui (experimental) — desktop window for iroh-toolbox\n\n\
     Experimental: this desktop interface may change or be removed in a future\n\
     release. The command-line tool (`iroh-toolbox`) is the primary interface.\n\n\
     Usage: iroh-toolbox-gui [--config FILE]\n\n\
     Options:\n  \
       --config FILE  Use an iroh-toolbox configuration file\n  \
       -V, --version  Show version information\n  \
       -h, --help     Show this help message"
}

fn short_version_text() -> &'static str {
    concat!("iroh-toolbox-gui v", env!("CARGO_PKG_VERSION"))
}

fn long_version_text() -> &'static str {
    concat!(
        "iroh-toolbox-gui ",
        include_str!(concat!(env!("OUT_DIR"), "/version.txt"))
    )
}

fn install_app_icon() {
    #[cfg(target_os = "windows")]
    {
        rune::set_app_icon_resource(1);
    }
    #[cfg(not(target_os = "windows"))]
    {
        const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/iroh-toolbox-256.png");
        let _ = rune::set_app_icon(APP_ICON_PNG);
    }
}

fn strip_config_eq(arg: &OsStr) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        arg.as_bytes()
            .strip_prefix(b"--config=")
            .map(|rest| PathBuf::from(OsStr::from_bytes(rest)))
    }
    #[cfg(not(unix))]
    {
        arg.to_str()
            .and_then(|s| s.strip_prefix("--config="))
            .map(PathBuf::from)
    }
}

fn is_macos_psn_arg(arg: &OsStr) -> bool {
    cfg!(target_os = "macos") && arg.to_str().is_some_and(|s| s.starts_with("-psn_"))
}

fn looks_like_flag(arg: &OsStr) -> bool {
    arg.to_str()
        .is_some_and(|s| s.starts_with('-') && s.len() > 1)
}

fn match_rune_flag(arg: &str) -> Option<(rune::tooling::FlagValue, bool)> {
    let flags = rune::tooling::flags();
    let (flag_part, has_inline_value) = match arg.split_once('=') {
        Some((name, _)) => (name, true),
        None => (arg, false),
    };
    let canonical = flag_part
        .strip_prefix("--rune-")
        .map(|rest| format!("--{rest}"));
    let candidate = canonical.as_deref().unwrap_or(flag_part);
    flags.iter().find_map(|spec| {
        let matched = spec.name == candidate || spec.short == Some(flag_part);
        if !matched {
            return None;
        }
        if has_inline_value && matches!(spec.value, rune::tooling::FlagValue::None) {
            return None;
        }
        Some((spec.value, has_inline_value))
    })
}

/// Parses CLI arguments using raw `OsString`s (safe for non-UTF-8 paths).
/// Rejects unknown flags instead of silently falling back to public relays.
fn parse_args_os(
    args: impl IntoIterator<Item = OsString>,
    allow_rune_flags: bool,
) -> Result<CliCommand, String> {
    let mut config: Option<PathBuf> = None;
    let mut rune_args = Vec::new();
    let mut iter = args.into_iter().peekable();

    while let Some(arg) = iter.next() {
        if is_macos_psn_arg(&arg) {
            continue;
        }
        if arg == "-h" || arg == "--help" {
            return Ok(CliCommand::Help);
        }
        if arg == "-V" {
            return Ok(CliCommand::ShortVersion);
        }
        if arg == "--version" {
            return Ok(CliCommand::LongVersion);
        }
        // Not listed in the help: the release checks use it on the packaged program.
        if arg == "--self-test" {
            let output = iter.next().and_then(|path| path.into_string().ok());
            return match output {
                Some(output) if !output.is_empty() && iter.next().is_none() => {
                    Ok(CliCommand::SelfTest { output })
                }
                _ => Err("--self-test takes one PNG file".into()),
            };
        }
        if arg == "--config" {
            if config.is_some() {
                return Err("--config may only be passed once".into());
            }
            let Some(path) = iter.next() else {
                return Err("missing value for --config".into());
            };
            if path.is_empty() || looks_like_flag(&path) {
                return Err("missing value for --config".into());
            }
            config = Some(PathBuf::from(path));
            continue;
        }
        if let Some(path) = strip_config_eq(&arg) {
            if config.is_some() {
                return Err("--config may only be passed once".into());
            }
            if path.as_os_str().is_empty() {
                return Err("empty value for --config".into());
            }
            config = Some(path);
            continue;
        }

        if allow_rune_flags
            && let Some(arg_str) = arg.to_str()
            && let Some((value_kind, has_inline_value)) = match_rune_flag(arg_str)
        {
            rune_args.push(arg_str.to_owned());
            if !has_inline_value {
                match value_kind {
                    rune::tooling::FlagValue::Required(_) => {
                        let Some(next) = iter.next() else {
                            return Err(format!("missing value for {arg_str}"));
                        };
                        let Some(next_str) = next.to_str() else {
                            return Err(format!("non-UTF-8 value for {arg_str}"));
                        };
                        rune_args.push(next_str.to_owned());
                    }
                    rune::tooling::FlagValue::Optional(_) => {
                        if let Some(next) = iter.peek()
                            && !looks_like_flag(next)
                            && let Some(next_str) = next.to_str()
                        {
                            rune_args.push(next_str.to_owned());
                            iter.next();
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }

        return Err(format!(
            "unknown argument: {} (try --help)",
            arg.to_string_lossy()
        ));
    }

    Ok(CliCommand::Run { config, rune_args })
}

fn app_spec() -> AppSpec<GuiApp> {
    let mut spec = AppSpec::without_init(text::WINDOW_TITLE, DEFAULT_WINDOW_SIZE, view::render);
    spec.min_size = Some(MIN_WINDOW_SIZE);
    spec.poll = Some(poll_app);
    #[cfg(any(test, debug_assertions))]
    {
        spec.scenes = SCENES;
    }
    spec
}

#[cfg(any(test, debug_assertions))]
type Scene = (&'static str, fn(&mut GuiApp));

/// Demo states for `--snap`, which only debug builds have.
#[cfg(any(test, debug_assertions))]
const SCENES: &[Scene] = &[
    ("main-dark", |app| app.state = AppState::demo_main(true)),
    ("join-dark", |app| {
        app.state = AppState::demo_main(true);
        app.state.chat.joining = true;
    }),
    ("files-dark", |app| {
        app.state = AppState::demo_main(true);
        app.state.select_tab(state::MainTab::Files);
    }),
    ("share-dark", |app| {
        app.state = AppState::demo_main(true);
        app.state
            .open_send_picker(PathBuf::from("/home/user/report.pdf"));
        app.state.select_file_mode(state::FileMode::Share);
    }),
    ("fetch-dark", |app| {
        app.state = AppState::demo_receive_code(true);
        app.state.open_fetch(None);
    }),
    ("machines-dark", |app| {
        app.state = AppState::demo_main(true);
        app.state.select_tab(state::MainTab::Machines);
    }),
    ("diag-dark", |app| {
        app.state = AppState::demo_main(true);
        app.state.select_tab(state::MainTab::Diagnostics);
    }),
    ("reminder-dark", |app| {
        app.state = AppState::demo_main(true);
        app.state.select_tab(state::MainTab::Diagnostics);
        app.state.request_diagnostic(state::Diagnostic::Ping);
    }),
    ("main-light", |app| app.state = AppState::demo_main(false)),
    ("empty-dark", |app| app.state = AppState::demo_empty(true)),
    ("empty-light", |app| app.state = AppState::demo_empty(false)),
    ("passphrase-dark", |app| {
        app.state = AppState::demo_passphrase(true)
    }),
    ("passphrase-light", |app| {
        app.state = AppState::demo_passphrase(false)
    }),
    ("send-code-dark", |app| {
        app.state = AppState::demo_send_code(true)
    }),
    ("receive-code-dark", |app| {
        app.state = AppState::demo_receive_code(true)
    }),
    ("number-dark", |app| app.state = AppState::demo_number(true)),
    ("replace-dark", |app| {
        app.state = AppState::demo_replace(true)
    }),
    ("inbox-dark", |app| app.state = AppState::demo_inbox(true)),
    ("takeover-dark", |app| {
        app.state = AppState::demo_takeover(true)
    }),
    ("own-number-dark", |app| {
        app.state = AppState::demo_own_number(true)
    }),
    ("resume-dark", |app| app.state = AppState::demo_resume(true)),
    ("send-picker-dark", |app| {
        app.state = AppState::demo_send_picker(true)
    }),
    ("remove-peer-dark", |app| {
        app.state = AppState::demo_remove_peer(true)
    }),
    ("quit-dark", |app| app.state = AppState::demo_quit(true)),
    ("chat-dark", |app| app.state = AppState::demo_chat(true)),
    ("diagnostics-dark", |app| {
        app.state = AppState::demo_diagnostics(true)
    }),
    ("error-dark", |app| {
        app.state = AppState::demo_main(true);
        let generation = app.state.load_generation;
        let _ = app.state.on_load_failed(
            generation,
            app::Failure {
                kind: app::FailureKind::Passphrase,
                details: "failed to decrypt identity key".into(),
            },
        );
    }),
];

/// Draws the main screen into the PNG file `output`, with built-in data and no display,
/// configuration, key or network. Release builds of Rune have no `--snap`, so this lays out the
/// real view and paints it with the software painter that Rune uses without a graphics card.
fn self_test(output: &str) -> Result<(), String> {
    use rune::render::cpu_boot::{CpuPainter, Scene, Target};

    const SCALE: f32 = 2.0;
    let mut app = GuiApp::new(None);
    app.state = AppState::demo_main(true);
    let mut rt = rune::Runtime::new(
        app,
        view::render,
        DEFAULT_WINDOW_SIZE,
        rune::Env::new(true, SCALE),
    );
    rt.frame(0.0);

    let width = (DEFAULT_WINDOW_SIZE.0 * SCALE) as u32;
    let height = (DEFAULT_WINDOW_SIZE.1 * SCALE) as u32;
    let mut painter = CpuPainter::new(1);
    painter.fill_masks(&mut rt.text.atlas);
    let mut scene = Scene::new(
        rt.instances(),
        &rt.text.atlas,
        &rt.images,
        (width, height),
        rt.clear_color(),
    )
    .fade_stops(rt.fade_stops());
    if !rt.spatial_nodes().is_empty() {
        scene = scene.spatial_nodes(rt.spatial_nodes());
    }
    let mut pixels = vec![0; width as usize * height as usize * 4];
    painter
        .paint(&scene, &mut Target::new(&mut pixels, width, height))
        .map_err(|reason| format!("cannot draw the main screen: {}", reason.name()))?;
    // The painter writes B, G, R, A.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = rune::FramePixels {
        width,
        height,
        scale: SCALE,
        rgba: pixels.into(),
    };
    let png = image.to_png().ok_or("cannot encode the image")?;
    std::fs::write(output, png).map_err(|error| format!("cannot write {output}: {error}"))
}

fn main() {
    use std::io::Write as _;

    let parsed = match parse_args_os(std::env::args_os().skip(1), cfg!(debug_assertions)) {
        Ok(CliCommand::Help) => {
            let _ = writeln!(std::io::stdout(), "{}", usage_text());
            return;
        }
        Ok(CliCommand::ShortVersion) => {
            let _ = writeln!(std::io::stdout(), "{}", short_version_text());
            return;
        }
        Ok(CliCommand::LongVersion) => {
            let _ = writeln!(std::io::stdout(), "{}", long_version_text());
            return;
        }
        Ok(CliCommand::SelfTest { output }) => {
            if let Err(message) = self_test(&output) {
                let _ = writeln!(std::io::stderr(), "iroh-toolbox-gui: {message}");
                std::process::exit(1);
            }
            return;
        }
        Ok(CliCommand::Run { config, rune_args }) => (config, rune_args),
        Err(message) => {
            let _ = writeln!(std::io::stderr(), "iroh-toolbox-gui: {message}");
            std::process::exit(2);
        }
    };
    let (config, rune_args) = parsed;

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => Arc::new(runtime),
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "iroh-toolbox-gui: failed to start runtime: {error}"
            );
            std::process::exit(1);
        }
    };

    rune::set_app_id("iroh-toolbox-gui");
    install_app_icon();
    let app = App::new(app_spec())
        .color_scheme(ColorScheme::System)
        .tab_visits_controls(true)
        .on_window_geometry(on_window_geometry)
        .on_close_request(on_close_request)
        .on_quit_request(on_quit_request)
        .args(rune_args);
    let handle = app.handle();
    let init_handle = handle.clone();
    let ready_handle = handle.clone();

    app.init(move || {
        GuiApp::new(Some(Backend {
            runtime,
            config,
            toolbox: None,
            settings_path: None,
            settings_saves: Arc::new(Mutex::new(SettingsSaveQueue::default())),
            jobs: HashMap::new(),
            handle: init_handle,
        }))
    })
    .on_ready(move |_| {
        ready_handle.update(|app, _| {
            app.start_initial_load();
        });
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{
        Modal, PairMode, PendingQuestion, TransferEntry, TransferKind, TransferOutcome,
        TransferStatus,
    };
    use iroh_toolbox::app::{Failure, FailureKind, Machine, PeerNameIssue, PeerRefusal, RelayInfo};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn test_runtime(state: AppState, dark: bool) -> Runtime<GuiApp> {
        let mut app = GuiApp::new(None);
        app.state = state;
        let mut rt = Runtime::new(app, view::render, DEFAULT_WINDOW_SIZE, Env::new(dark, 1.0));
        rt.set_tab_visits_controls(true);
        rt.frame(0.0);
        rt
    }

    fn click(rt: &mut Runtime<GuiApp>, key: &str) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("missing control {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn key(rt: &mut Runtime<GuiApp>, key: Key) {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }

    fn assert_label(rt: &Runtime<GuiApp>, id: &str, expected: &str) {
        assert!(
            rt.accessibility_tree().nodes.iter().any(|(_, node)| {
                node.author_id() == Some(id) && node.label() == Some(expected)
            }),
            "element {id} must have accessible label {expected:?}",
        );
    }

    fn all_visible_texts(rt: &Runtime<GuiApp>) -> Vec<String> {
        rt.elements().into_iter().filter_map(|e| e.text).collect()
    }

    fn focused_key(rt: &Runtime<GuiApp>) -> Option<String> {
        rt.elements()
            .into_iter()
            .find(|e| e.focused)
            .and_then(|e| e.key)
    }

    fn os_args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn parse_args_validates_config_and_rejects_unknown_flags() {
        let parsed = parse_args_os(
            os_args(&["--config", "/tmp/custom.toml", "--snap", "out.png"]),
            true,
        )
        .expect("valid debug args");
        assert_eq!(
            parsed,
            CliCommand::Run {
                config: Some(PathBuf::from("/tmp/custom.toml")),
                rune_args: vec!["--snap".into(), "out.png".into()],
            }
        );

        let eq = parse_args_os(os_args(&["--config=/tmp/a.toml"]), false).expect("valid = form");
        assert_eq!(
            eq,
            CliCommand::Run {
                config: Some(PathBuf::from("/tmp/a.toml")),
                rune_args: Vec::new(),
            }
        );

        assert_eq!(
            parse_args_os(os_args(&["--help"]), false),
            Ok(CliCommand::Help)
        );
        assert_eq!(parse_args_os(os_args(&["-h"]), true), Ok(CliCommand::Help));
        assert_eq!(
            parse_args_os(os_args(&["-V"]), false),
            Ok(CliCommand::ShortVersion)
        );
        assert_eq!(
            parse_args_os(os_args(&["--version"]), true),
            Ok(CliCommand::LongVersion)
        );
        assert!(usage_text().to_ascii_lowercase().contains("experimental"));
        assert!(usage_text().contains("may change or be removed"));
        assert_eq!(
            short_version_text(),
            concat!("iroh-toolbox-gui v", env!("CARGO_PKG_VERSION"))
        );
        assert!(long_version_text().contains("  Commit    "));
        assert!(long_version_text().contains("  Platform  "));
        assert!(long_version_text().contains("experimental"));
        #[cfg(not(target_os = "windows"))]
        {
            const PNG: &[u8] = include_bytes!("../../assets/iroh-toolbox-256.png");
            assert!(PNG.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(rune::set_app_icon(PNG).is_ok());
        }

        let scene_named_config = parse_args_os(os_args(&["--scene", "--config"]), true)
            .expect("value belonging to --scene");
        assert_eq!(
            scene_named_config,
            CliCommand::Run {
                config: None,
                rune_args: vec!["--scene".into(), "--config".into()],
            }
        );

        assert!(parse_args_os(os_args(&["--confg", "private.toml"]), true).is_err());
        assert!(parse_args_os(os_args(&["--direct-only"]), true).is_err());
        assert!(parse_args_os(os_args(&["--snap", "out.png"]), false).is_err());
        assert!(parse_args_os(os_args(&["--config"]), true).is_err());
        assert!(parse_args_os(os_args(&["--config="]), true).is_err());
        assert!(parse_args_os(os_args(&["--config", "--snap", "out.png"]), true).is_err());
        assert!(
            parse_args_os(
                os_args(&["--config", "a.toml", "--config", "b.toml"]),
                false
            )
            .is_err()
        );

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let raw_path = OsString::from_vec(b"/tmp/cfg-\xff.toml".to_vec());
            let parsed = parse_args_os(vec![OsString::from("--config"), raw_path.clone()], false)
                .expect("non-UTF-8 config path accepted");
            assert_eq!(
                parsed,
                CliCommand::Run {
                    config: Some(PathBuf::from(raw_path)),
                    rune_args: Vec::new(),
                }
            );
        }
    }

    #[test]
    fn kit_text_contrast_meets_floor_in_light_and_dark_themes() {
        for dark in [false, true] {
            for increased in [false, true] {
                let base = rune_kit::Kit::neutral(dark);
                let adapted = if increased {
                    base.increased_contrast()
                } else {
                    base
                };
                let held = view::with_accent(adapted).legible_text();
                let shortfalls = held.text_short_of_floor();
                assert!(
                    shortfalls.is_empty(),
                    "contrast shortfalls for dark={dark}, increased={increased}: {shortfalls:?}"
                );
            }
        }
    }

    #[test]
    fn control_edges_and_switches_are_visible_in_both_themes() {
        let floor = view::CONTROL_CONTRAST;
        for dark in [false, true] {
            let neutral = rune_kit::Kit::neutral(dark).legible_text();
            let k = view::legible_controls(neutral.clone());
            let pages = [k.c.bg_base, k.c.layer_01];
            let ring = k
                .elevation
                .button_neutral
                .iter()
                .find(|shadow| shadow.blur == 0.0)
                .expect("outline of a neutral button");
            let switch = view::switch_kit(&k);
            for page in pages {
                assert!(view::control_edge(&k).contrast(page) >= floor);
                assert!(ring.color.contrast(page) >= floor);
                assert!(switch.c.surface_base.contrast(page) >= floor);
            }
            assert!(switch.c.surface_base.contrast(switch.c.std_icon_invert) >= floor);
            // A disabled switch is fainter than an enabled one that is off.
            assert!(
                switch.c.surface_disabled.contrast(k.c.bg_base)
                    < switch.c.surface_base.contrast(k.c.bg_base)
            );
            // Badges and progress bars keep the colours of the theme.
            assert_eq!(k.c.surface_base, neutral.c.surface_base);
            assert_eq!(k.c.border_base, neutral.c.border_base);
        }
    }

    #[test]
    fn quit_dialog_hides_the_open_question_and_own_number_stays_on_every_tab() {
        let mut rt = test_runtime(AppState::demo_number(true), true);
        assert!(rt.find("number-input").is_some());
        rt.update(|app, _| {
            app.state.modal = Some(Modal::QuitConfirm {
                active: Default::default(),
            });
        });
        rt.frame(1.0);
        assert!(rt.find("number-input").is_none());

        let mut state = AppState::demo_main(true);
        state.own_numbers.push(crate::state::OwnNumber {
            job_id: 9,
            operation: "Pairing".into(),
            mine: "123 456".into(),
        });
        for tab in [
            crate::state::MainTab::Files,
            crate::state::MainTab::Chat,
            crate::state::MainTab::Diagnostics,
        ] {
            state.tab = tab;
            let mut shown = AppState::demo_main(true);
            shown.own_numbers.clone_from(&state.own_numbers);
            shown.tab = tab;
            let rt = test_runtime(shown, true);
            assert!(all_visible_texts(&rt).iter().any(|t| t == "123 456"));
        }
    }

    #[test]
    fn a_code_started_from_another_tab_is_scrolled_into_view() {
        let mut state = AppState::demo_main(true);
        state.tab = crate::state::MainTab::Diagnostics;
        let mut rt = test_runtime(state, true);
        rt.set_viewport(MIN_WINDOW_SIZE, 1.0);
        rt.frame(1.0);
        rt.update(|app, tx| {
            app.state.modal = Some(Modal::Pair {
                mode: PairMode::Choose,
                code_error: None,
            });
            let effects = app.state.start_pair_create_code();
            app.dispatch(effects, tx);
        });
        for step in 0..60 {
            rt.frame(2.0 + f64::from(step) / 30.0);
        }
        let id = rt.state.state.transfers[0].id;
        let code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
        rt.update(|app, tx| {
            let effects = app.state.on_job_event(id, Event::Code(code), 5.0);
            app.dispatch(effects, tx);
        });
        for step in 0..60 {
            rt.frame(6.0 + f64::from(step) / 30.0);
        }
        let key = format!("transfer-{id}");
        let row = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .expect("transfer row");
        let [_, y, _, h] = row.rect;
        assert!(
            y >= 0.0 && y + h <= MIN_WINDOW_SIZE.1 + 1.0,
            "row at {y} with height {h} is outside the window"
        );
    }

    #[test]
    fn self_test_takes_one_file_and_is_not_in_the_help() {
        assert_eq!(
            parse_args_os(os_args(&["--self-test", "a.png"]), false),
            Ok(CliCommand::SelfTest {
                output: "a.png".into()
            })
        );
        for args in [&["--self-test"][..], &["--self-test", "a.png", "b"]] {
            assert!(parse_args_os(os_args(args), false).is_err());
        }
        assert!(!usage_text().contains("self-test"));
    }

    #[test]
    fn self_test_draws_the_main_screen_or_says_why_not() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("main.png");
        self_test(output.to_str().unwrap()).unwrap();
        let png = std::fs::read(&output).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(png[16..20], 1440_u32.to_be_bytes());
        assert_eq!(png[20..24], 1120_u32.to_be_bytes());
        // A blank window compresses to a few kilobytes.
        assert!(png.len() > 20_000, "{} bytes", png.len());

        let missing = dir.path().join("missing").join("main.png");
        let error = self_test(missing.to_str().unwrap()).unwrap_err();
        assert!(error.contains("cannot write"), "{error}");
    }

    #[test]
    fn main_screen_renders_machine_relay_peers_and_a11y_names_in_both_themes() {
        for dark in [false, true] {
            let mut state = AppState::demo_main(dark);
            state.theme_override = None;
            let mut rt = test_runtime(state, dark);
            click(&mut rt, "tab-machines");
            let texts = all_visible_texts(&rt);
            for expected in [
                "laptop",
                "Public relays",
                "nas",
                "desktop",
                "paired 2026-12-03",
            ] {
                assert!(texts.iter().any(|t| t == expected), "{expected}");
            }
            assert!(rt.find("pair-button").is_some());
            for (id, label) in [
                ("peer-send-0", "Send to nas"),
                ("peer-more-0", "More actions for nas"),
                ("peer-send-1", "Send to desktop"),
                ("peer-more-1", "More actions for desktop"),
            ] {
                assert_label(&rt, id, label);
            }
            click(&mut rt, "tab-files");
            assert_label(&rt, "drop-zone", text::DROP_ZONE_LABEL);
            click(&mut rt, "mode-receive");
            assert_label(&rt, "inbox-switch", text::INBOX_LABEL);
        }
    }

    #[test]
    fn main_screen_shows_empty_peers_message_and_custom_relay() {
        let mut state = AppState::new();
        let generation = state.begin_initial_load().unwrap();
        state.on_loaded(
            generation,
            Machine {
                name: "workstation".into(),
                short_key: "deadbeef".into(),
                protected: false,
                relay: RelayInfo::Custom("https://relay.example.com".into()),
            },
            Vec::new(),
            GuiSettings::default(),
        );
        let mut rt = test_runtime(state, true);
        click(&mut rt, "local-machine");
        let texts = all_visible_texts(&rt);
        assert!(texts.iter().any(|t| t == "workstation"));
        assert!(
            texts
                .iter()
                .any(|t| t == "Relay: https://relay.example.com")
        );
        assert!(texts.iter().any(|t| t == text::NO_PEERS_MESSAGE));
        assert!(rt.find("peers-empty").is_some());
        assert!(rt.find("protected-badge").is_none());
    }

    #[test]
    fn passphrase_dialog_hides_secret_from_a11y_and_cancels_on_escape() {
        let mut rt = test_runtime(AppState::demo_passphrase(true), true);
        assert!(rt.find("passphrase-input").is_some());
        assert!(rt.find("passphrase-unlock").is_some());
        assert!(rt.find("passphrase-cancel").is_some());

        rt.update(|app, _| app.inputs.passphrase.insert("super-secret-passphrase"));
        rt.frame(1.0 / 60.0);
        let a11y_json = rt.accessibility_json().to_string();
        assert!(!a11y_json.contains("super-secret-passphrase"));

        let (rx, ry) = rt.find("passphrase-reveal").expect("reveal toggle");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.inputs.passphrase.is_revealed());
        let revealed_a11y = rt.accessibility_json().to_string();
        assert!(!revealed_a11y.contains("super-secret-passphrase"));

        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.questions.is_empty());
        assert!(rt.state.inputs.passphrase.is_empty());
        assert!(!rt.state.inputs.passphrase.is_revealed());
    }

    #[test]
    fn passphrase_dialog_tab_focus_order_and_enter_activation() {
        let mut rt = test_runtime(AppState::demo_passphrase(true), true);
        rt.update(|app, _| app.inputs.passphrase.insert("secret"));
        rt.frame(1.0 / 60.0);

        assert_eq!(focused_key(&rt).as_deref(), Some("passphrase-input"));
        let mut visited = vec![focused_key(&rt).unwrap()];
        for _ in 0..3 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
            visited.push(focused_key(&rt).expect("focused control"));
        }
        assert_eq!(
            visited,
            vec![
                "passphrase-input",
                "passphrase-reveal",
                "passphrase-cancel",
                "passphrase-unlock",
            ]
        );

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.questions.is_empty());
        assert!(rt.state.inputs.passphrase.is_empty());
    }

    #[test]
    fn send_code_screen_and_completed_reception_render_expected_copy() {
        for dark in [false, true] {
            let rt = test_runtime(AppState::demo_send_code(dark), dark);
            let texts = all_visible_texts(&rt);
            assert!(
                texts
                    .iter()
                    .any(|t| t.contains("abacus") && t.contains("ability")),
                "six words must be displayed"
            );
            assert!(texts.iter().any(|t| t == text::SEND_CODE_CLI_HINT));
            assert!(texts.iter().any(|t| t.contains("4:25 left")));
            assert!(
                texts
                    .iter()
                    .any(|t| t == "Received report.pdf — 1 file, 2.0 MiB, verified")
            );
            assert!(rt.find("transfer-copy-code-1").is_some());
            assert!(rt.find("transfer-stop-1").is_some());
            assert!(rt.find("transfer-show-2").is_some());
        }
    }

    #[test]
    fn number_dialog_shows_operation_and_attempts_cannot_be_skipped_and_cancels_on_escape() {
        let mut rt = test_runtime(AppState::demo_number(true), true);
        let texts = all_visible_texts(&rt);
        assert!(texts.iter().any(|t| t == text::NUMBER_TITLE));
        assert!(texts.iter().any(|t| t == "Sending photos"));
        assert!(texts.iter().any(|t| t == "418 052"));
        assert!(texts.iter().any(|t| t == "2 attempts left"));
        assert!(texts.iter().any(|t| t == text::NUMBER_MISMATCH_RETRY));
        assert!(
            !texts
                .iter()
                .any(|t| t.to_ascii_lowercase().contains("skip")),
            "number confirmation must never offer a skip option"
        );

        // Typing a number and submitting clears the input buffer and dismisses the prompt.
        rt.key(KeyEvent {
            key: Key::Text("901 234".into()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.inputs.number.text, "901 234");
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.questions.is_empty());
        assert!(rt.state.inputs.number.text.is_empty());

        // Escape also cancels and clears any typed digits.
        let mut rt2 = test_runtime(AppState::demo_number(false), false);
        rt2.key(KeyEvent {
            key: Key::Text("123".into()),
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        rt2.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        assert!(rt2.state.state.questions.is_empty());
        assert!(rt2.state.inputs.number.text.is_empty());
    }

    #[test]
    fn replace_dialog_defaults_to_cancel_and_enter_never_triggers_replace() {
        // 1. Default autofocus is Cancel; pressing Enter triggers Cancel (false).
        let mut rt = test_runtime(AppState::demo_replace(true), true);
        let texts = all_visible_texts(&rt);
        assert!(texts.iter().any(|t| t == text::REPLACE_TITLE));
        assert!(texts.iter().any(|t| t == "report.pdf"));
        assert!(texts.iter().any(|t| t == "photos"));
        assert_eq!(focused_key(&rt).as_deref(), Some("replace-cancel"));

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.questions.is_empty());
        assert_eq!(rt.state.state.last_replace_answer, Some(false));

        // 2. Tab to Replace, then press Enter: Enter must NEVER trigger Replace!
        //    Because Replace sets press_on_return(false) and Cancel is default_button,
        //    Enter routes to Cancel (false).
        let mut rt2 = test_runtime(AppState::demo_replace(true), true);
        rt2.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        assert_eq!(focused_key(&rt2).as_deref(), Some("replace-confirm"));
        rt2.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        assert!(rt2.state.state.questions.is_empty());
        assert_eq!(rt2.state.state.last_replace_answer, Some(false));

        // 3. Escape cancels (false).
        let mut rt3 = test_runtime(AppState::demo_replace(false), false);
        rt3.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt3.frame(1.0 / 60.0);
        assert!(rt3.state.state.questions.is_empty());
        assert_eq!(rt3.state.state.last_replace_answer, Some(false));

        // 4. Explicit pointer click on Replace confirms (true).
        let mut rt4 = test_runtime(AppState::demo_replace(true), true);
        let (rx, ry) = rt4.find("replace-confirm").expect("replace button");
        rt4.pointer_down(rx, ry);
        rt4.pointer_up(rx, ry);
        rt4.frame(1.0 / 60.0);
        assert!(rt4.state.state.questions.is_empty());
        assert_eq!(rt4.state.state.last_replace_answer, Some(true));
    }

    #[test]
    fn receive_code_pair_and_peer_name_validate_and_dismiss_on_escape() {
        let mut state = AppState::demo_main(true);
        state.files.folder = Some(PathBuf::from("/home/user/Downloads"));
        let mut rt = test_runtime(state, true);
        click(&mut rt, "tab-files");
        click(&mut rt, "mode-receive");
        click(&mut rt, "receive-code-input");
        key(&mut rt, Key::Text("invalid".into()));
        click(&mut rt, "receive-submit");
        assert!(rt.state.state.modal.is_none());
        assert!(rt.state.state.transfers.is_empty());
        assert!(
            all_visible_texts(&rt)
                .iter()
                .any(|t| t == text::CODE_INVALID_ERROR)
        );
        click(&mut rt, "tab-machines");
        assert!(rt.state.inputs.receive_code.text.is_empty());

        click(&mut rt, "pair-button");
        click(&mut rt, "pair-type-button");
        assert!(rt.find("pair-code-input").is_some());
        key(&mut rt, Key::Escape);
        assert!(rt.state.state.modal.is_none());

        // PeerName conflict modal validates via app::check_name and cancels on Escape.
        let mut pn_state = AppState::demo_main(true);
        pn_state.questions.push_back(PendingQuestion::PeerName {
            job_id: 3,
            operation: text::PAIRING_TITLE.into(),
            issue: PeerNameIssue::Taken {
                name: "nas".into(),
                machine: "abcd1234".into(),
            },
            reason: "taken".into(),
            validation_error: None,
            reply: None,
        });
        let mut pn_rt = test_runtime(pn_state, true);
        pn_rt.key(KeyEvent {
            key: Key::Text("bad/name".into()),
            mods: Mods::default(),
        });
        pn_rt.frame(1.0 / 60.0);
        pn_rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        pn_rt.frame(1.0 / 60.0);
        assert!(!pn_rt.state.state.questions.is_empty());
        pn_rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        pn_rt.frame(1.0 / 60.0);
        assert!(pn_rt.state.state.questions.is_empty());
    }

    #[test]
    fn every_failure_kind_renders_cleanly_in_transfer_card_without_cli_flags() {
        let kinds = [
            FailureKind::NoAnswer,
            FailureKind::WrongCode,
            FailureKind::NumberRefused,
            FailureKind::NumberSkipped,
            FailureKind::TooLarge,
            FailureKind::PeerNotReceiving { peer: "nas".into() },
            FailureKind::PeerUnavailable { peer: "nas".into() },
            FailureKind::PeerRefused {
                peer: "nas".into(),
                reason: PeerRefusal::TooLarge,
            },
            FailureKind::PeerRefused {
                peer: "nas".into(),
                reason: PeerRefusal::Exists,
            },
            FailureKind::PeerRefused {
                peer: "nas".into(),
                reason: PeerRefusal::UnsafeNames,
            },
            FailureKind::PeerRefused {
                peer: "nas".into(),
                reason: PeerRefusal::HiddenNames,
            },
            FailureKind::PeerRefused {
                peer: "nas".into(),
                reason: PeerRefusal::Busy,
            },
            FailureKind::PeerRefused {
                peer: "nas".into(),
                reason: PeerRefusal::Failed,
            },
            FailureKind::NotPaired { peer: "nas".into() },
            FailureKind::Lost {
                kept: Some(1024 * 1024),
            },
            FailureKind::Lost { kept: None },
            FailureKind::OutcomeUnknown { peer: "nas".into() },
            FailureKind::Destination,
            FailureKind::DestinationCodeUsed,
            FailureKind::SenderStopped,
            FailureKind::TimedOut {
                kept: Some(1024 * 1024),
            },
            FailureKind::TimedOut { kept: None },
            FailureKind::SlotBusy,
            FailureKind::Passphrase,
            FailureKind::Offline,
            FailureKind::Stopped {
                kept: Some(512 * 1024),
            },
            FailureKind::Stopped { kept: None },
            FailureKind::Other,
        ];

        let code = Code::parse("abacus-abdomen-abdominal-abide-abiding-ability").unwrap();
        for kind in kinds {
            let failure = Failure {
                kind: kind.clone(),
                details: "internal --max-bytes --force detail".into(),
            };
            let notice = crate::errors::describe_failure(&failure);
            let kept = match kind {
                FailureKind::Lost { kept }
                | FailureKind::TimedOut { kept }
                | FailureKind::Stopped { kept } => kept,
                _ => None,
            };
            let mut state = AppState::demo_main(true);
            state.transfers.push(TransferEntry {
                id: 1,
                kind: TransferKind::ReceiveWithCode {
                    code: Some(code.clone()),
                    folder: PathBuf::from("/tmp/out"),
                },
                title: text::RECEIVING_WITH_CODE_TITLE.into(),
                status: TransferStatus::Failed {
                    notice: notice.clone(),
                    kept_bytes: kept,
                    discarded: false,
                    discarding: false,
                },
                details_expanded: false,
                info_note: None,
            });
            let mut rt = test_runtime(state, true);
            click(&mut rt, "transfer-bar");
            let texts = all_visible_texts(&rt);
            assert!(
                texts.iter().any(|t| t == &notice.message),
                "missing expected message for {kind:?}"
            );
            assert!(
                texts
                    .iter()
                    .all(|t| !t.contains("--max-bytes") && !t.contains("--force")),
                "collapsed card must not show CLI flags for {kind:?}"
            );
            if kept.is_some() {
                assert!(rt.find("transfer-resume-1").is_some());
                assert!(rt.find("transfer-discard-1").is_some());
            }
        }

        // Also check unconfirmed pairing warning renders on Done(Paired { confirmed: false }).
        let mut unconf = AppState::demo_main(true);
        unconf.transfers.push(TransferEntry {
            id: 2,
            kind: TransferKind::Pair {
                creating_code: true,
                typed_code: None,
            },
            title: text::PAIRING_TITLE.into(),
            status: TransferStatus::Done(TransferOutcome::Paired {
                peer_name: "nas".into(),
                confirmed: false,
            }),
            details_expanded: false,
            info_note: None,
        });
        let mut unconf_rt = test_runtime(unconf, true);
        click(&mut unconf_rt, "transfer-bar");
        let unconf_texts = all_visible_texts(&unconf_rt);
        assert!(unconf_texts.iter().any(|t| t == "Paired with nas"));
        assert!(
            unconf_texts
                .iter()
                .any(|t| t == text::PAIRED_UNCONFIRMED_WARNING)
        );
    }

    #[test]
    fn startup_error_screen_tab_order_details_and_retry() {
        let mut state = AppState::new();
        let generation = state.begin_initial_load().unwrap();
        state.on_load_failed(
            generation,
            Failure {
                kind: FailureKind::Other,
                details: "bad config --max-bytes".into(),
            },
        );
        let mut rt = test_runtime(state, true);
        let texts = all_visible_texts(&rt);
        assert!(texts.iter().any(|t| t == text::ERR_OTHER));
        assert!(!texts.iter().any(|t| t.contains("bad config")));

        let mut focused_order = Vec::new();
        for _ in 0..3 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
            focused_order.push(focused_key(&rt).expect("focused button"));
        }
        assert_eq!(
            focused_order,
            vec![
                "error-primary-action",
                "error-retry-action",
                "error-details-toggle",
            ]
        );

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.details_expanded);
        assert!(
            all_visible_texts(&rt)
                .iter()
                .any(|t| t.contains("bad config"))
        );
    }

    #[test]
    fn inbox_screen_and_takeover_warning_render_and_dismiss_only_on_click() {
        for dark in [false, true] {
            let mut rt = test_runtime(AppState::demo_takeover(dark), dark);
            let texts = all_visible_texts(&rt);
            assert!(
                texts
                    .iter()
                    .any(|t| t == "Waiting, saving to /home/user/Downloads")
            );
            click(&mut rt, "transfer-bar");
            let texts = all_visible_texts(&rt);
            assert!(texts.iter().any(|t| t == "photos → nas"));
            assert!(
                texts
                    .iter()
                    .any(|t| t == "Received notes.pdf from desktop — 1 file, 1.5 MiB, verified")
            );
            assert!(texts.iter().any(|t| t == text::TAKEOVER_TITLE));
            assert!(texts.iter().any(|t| t.contains("id rotate --address")));
            assert!(rt.find("transfer-show-2").is_some());
            assert!(rt.find("takeover-warning").is_some());

            // AddressRestored keeps the takeover warning visible until user explicitly dismisses it.
            rt.update(|app, tx| {
                let fx = app.state.on_job_event(
                    10,
                    Event::Warning(iroh_toolbox::app::Warning::AddressRestored {
                        slot: "default".into(),
                    }),
                    2.0,
                );
                app.dispatch(fx, tx);
            });
            rt.frame(1.0 / 60.0);
            assert!(rt.find("takeover-warning").is_some());
            assert!(
                all_visible_texts(&rt)
                    .iter()
                    .any(|t| t.contains("back on the relay"))
            );
            let close = rt
                .elements()
                .into_iter()
                .find(|e| e.path.ends_with("/takeover-warning/close"))
                .expect("warning dismiss button");
            click(&mut rt, &close.path);
            assert!(rt.state.state.takeover_warning.is_none());
            assert!(rt.find("takeover-warning").is_none());
        }
    }

    #[test]
    fn file_selection_and_target_are_kept_across_send_and_share_until_confirmation() {
        let mut rt = test_runtime(AppState::demo_main(true), true);
        click(&mut rt, "tab-machines");
        click(&mut rt, "peer-send-0");
        assert_eq!(rt.state.state.files.target.as_deref(), Some("nas"));
        assert!(rt.find("drop-zone").is_some());
        click(&mut rt, "send-confirm");
        assert!(rt.state.state.transfers.is_empty());

        let path = PathBuf::from("/tmp/photos");
        rt.update(|app, tx| {
            let effects = app
                .state
                .on_file_chosen(state::FilePurpose::SendAny, path.clone());
            app.dispatch(effects, tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("selected-item").is_some());
        assert!(rt.find("send-with-code-button").is_some());
        assert!(rt.find("send-peer-option-0").is_some());
        click(&mut rt, "send-peer-option-1");
        assert_eq!(rt.state.state.files.target.as_deref(), Some("desktop"));

        click(&mut rt, "mode-share");
        assert_eq!(rt.state.state.files.item.as_ref(), Some(&path));
        assert!(rt.find("send-offer-once-button").is_some());
        click(&mut rt, "send-offer-share-button");
        assert!(rt.state.state.files.keep_sharing);
        click(&mut rt, "mode-send");
        assert_eq!(rt.state.state.files.item.as_ref(), Some(&path));
        assert_eq!(rt.state.state.files.target.as_deref(), Some("desktop"));
        assert!(rt.state.state.transfers.is_empty());
        click(&mut rt, "send-confirm");
        assert!(rt.state.state.transfers_open);
        assert_eq!(rt.state.state.transfers.len(), 1);
        assert_eq!(rt.state.state.transfers[0].title, "photos → desktop");
        click(&mut rt, "transfer-bar");
        assert!(!rt.state.state.transfers_open);
        assert!(rt.find("files-panel").is_some());
    }

    #[test]
    fn peer_menu_disables_rename_and_remove_during_pairing() {
        let mut rt = test_runtime(AppState::demo_main(true), true);
        click(&mut rt, "tab-machines");
        assert!(rt.find("peer-fetch-0").is_some());

        // 2. Peer `⋯` menu opens Rename… and Remove… when idle.
        let (mx, my) = rt.find("peer-more-0").expect("peer menu trigger");
        rt.pointer_down(mx, my);
        rt.pointer_up(mx, my);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("peer-menu-rename-0").is_some());
        assert!(rt.find("peer-menu-remove-0").is_some());

        let (rx, ry) = rt.find("peer-menu-rename-0").expect("rename item");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(1.0 / 60.0);
        assert!(matches!(
            &rt.state.state.modal,
            Some(Modal::RenamePeer { old_name, .. }) if old_name == "nas"
        ));
        // Invalid name is rejected inline; Escape cancels cleanly.
        rt.update(|app, _| app.inputs.rename = TextEdit::new("bad/name"));
        rt.frame(1.0 / 60.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(matches!(
            &rt.state.state.modal,
            Some(Modal::RenamePeer { error: Some(_), .. })
        ));
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.modal.is_none());

        // 3. During active pairing, clicking Rename… or Remove… in `⋯` does nothing.
        rt.update(|app, tx| {
            let fx = app.state.open_pair_modal();
            app.dispatch(fx, tx);
            let fx2 = app.state.start_pair_create_code();
            app.dispatch(fx2, tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.has_active_pairing());
        click(&mut rt, "tab-machines");
        let (mx, my) = rt.find("peer-more-0").expect("peer menu trigger");
        rt.pointer_down(mx, my);
        rt.pointer_up(mx, my);
        rt.frame(1.0 / 60.0);
        click(&mut rt, "peer-menu-rename-0");
        assert!(
            rt.state.state.modal.is_none(),
            "rename must stay disabled while pairing"
        );
        if rt.find("peer-menu-remove-0").is_none() {
            click(&mut rt, "peer-more-0");
        }
        click(&mut rt, "peer-menu-remove-0");
        assert!(
            rt.state.state.modal.is_none(),
            "remove must stay disabled while pairing"
        );
    }

    #[test]
    fn remove_peer_dialog_defaults_to_cancel_and_enter_never_triggers_remove() {
        // 1. Autofocus is Cancel; Enter triggers Cancel (false).
        let mut rt = test_runtime(AppState::demo_remove_peer(true), true);
        let texts = all_visible_texts(&rt);
        assert!(texts.iter().any(|t| t == "Remove nas?"));
        assert!(
            texts
                .iter()
                .any(|t| t == "The next connection from nas is refused. Open sessions continue.")
        );
        assert_eq!(focused_key(&rt).as_deref(), Some("remove-peer-cancel"));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.modal.is_none());
        assert_eq!(rt.state.state.last_remove_confirmed, Some(false));

        // 2. Tab to Remove + Enter NEVER triggers Remove (routes to default_button Cancel).
        let mut rt2 = test_runtime(AppState::demo_remove_peer(true), true);
        rt2.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        assert_eq!(focused_key(&rt2).as_deref(), Some("remove-peer-confirm"));
        rt2.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        assert!(rt2.state.state.modal.is_none());
        assert_eq!(rt2.state.state.last_remove_confirmed, Some(false));

        // 3. Escape cancels (false).
        let mut rt3 = test_runtime(AppState::demo_remove_peer(false), false);
        rt3.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt3.frame(1.0 / 60.0);
        assert!(rt3.state.state.modal.is_none());
        assert_eq!(rt3.state.state.last_remove_confirmed, Some(false));

        // 4. Explicit pointer click on Remove confirms (true).
        let mut rt4 = test_runtime(AppState::demo_remove_peer(true), true);
        let (rx, ry) = rt4.find("remove-peer-confirm").expect("remove button");
        rt4.pointer_down(rx, ry);
        rt4.pointer_up(rx, ry);
        rt4.frame(1.0 / 60.0);
        assert_eq!(rt4.state.state.last_remove_confirmed, Some(true));
    }

    #[test]
    fn quit_dialog_defaults_to_cancel_and_enter_never_triggers_stop_and_quit() {
        // 1. Autofocus is Cancel; Enter triggers Cancel (false).
        let mut rt = test_runtime(AppState::demo_quit(true), true);
        let texts = all_visible_texts(&rt);
        assert!(
            texts
                .iter()
                .any(|t| t == "2 transfers are running. Stop them and quit?")
        );
        assert_eq!(focused_key(&rt).as_deref(), Some("quit-cancel"));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.state.modal.is_none());
        assert!(!rt.state.state.quitting);
        assert_eq!(rt.state.state.last_quit_confirmed, Some(false));

        // 2. Tab to Stop and quit + Enter NEVER triggers Stop and quit!
        let mut rt2 = test_runtime(AppState::demo_quit(true), true);
        rt2.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        assert_eq!(focused_key(&rt2).as_deref(), Some("quit-confirm"));
        rt2.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt2.frame(1.0 / 60.0);
        assert!(rt2.state.state.modal.is_none());
        assert!(!rt2.state.state.quitting);
        assert_eq!(rt2.state.state.last_quit_confirmed, Some(false));

        // 3. Escape cancels (false).
        let mut rt3 = test_runtime(AppState::demo_quit(false), false);
        rt3.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt3.frame(1.0 / 60.0);
        assert!(rt3.state.state.modal.is_none());
        assert!(!rt3.state.state.quitting);
        assert_eq!(rt3.state.state.last_quit_confirmed, Some(false));

        // 4. Explicit pointer click on Stop and quit confirms (true) and enters quitting state.
        let mut rt4 = test_runtime(AppState::demo_quit(true), true);
        let (qx, qy) = rt4.find("quit-confirm").expect("quit confirm button");
        rt4.pointer_down(qx, qy);
        rt4.pointer_up(qx, qy);
        rt4.frame(1.0 / 60.0);
        assert!(rt4.state.state.quitting);
        assert_eq!(rt4.state.state.last_quit_confirmed, Some(true));
    }

    #[test]
    fn diagnostics_tab_renders_relay_ping_and_benchmark_results_in_both_themes() {
        for dark in [false, true] {
            let mut state = AppState::demo_diagnostics(dark);
            state.theme_override = None;
            state.select_tab(state::MainTab::Chat);
            let mut rt = test_runtime(state, dark);
            click(&mut rt, "tab-diag");
            let texts = all_visible_texts(&rt);
            assert!(texts.iter().any(|t| t == text::DIAG_RELAY_HEADING));
            assert!(texts.iter().any(|t| t == text::DIAG_RELAY_ONLINE));
            assert!(texts.iter().any(|t| t == text::DIAG_PING_SERVE_WAITING));
            assert!(texts.iter().any(|t| t.contains("13.5 ms avg")));
            assert!(texts.iter().any(|t| t.contains("159.8 Mbit/s")));
            assert!(texts.iter().any(|t| t.contains("186.4 Mbit/s")));
            assert!(rt.find("main-tabs").is_some());
            assert!(rt.find("diag-relay-check").is_some());
            assert!(rt.find("diag-ping-server-switch").is_some());
            assert!(rt.find("diag-ping-start").is_some());
            assert!(rt.find("diag-bench-server-switch").is_some());
            assert!(rt.find("diag-bench-start").is_some());
            click(&mut rt, "diag-ping-results");
            assert!(
                all_visible_texts(&rt)
                    .iter()
                    .any(|t| t.contains("14.20 ms"))
            );
            click(&mut rt, "diag-results-done");
            click(&mut rt, "diag-bench-results");
            assert!(
                all_visible_texts(&rt)
                    .iter()
                    .any(|t| t.contains("159.8 Mbit/s") && t.contains("16.0 MiB"))
            );
            key(&mut rt, Key::Escape);
            assert!(rt.state.state.modal.is_none());
        }
    }

    #[test]
    fn chat_opens_by_default_and_offers_three_distinct_paths() {
        use state::{ChatSessionState, ChatStartMode, MainTab};
        let mut rt = test_runtime(AppState::demo_main(true), true);
        assert_eq!(AppState::new().tab, MainTab::Chat);
        assert_eq!(rt.state.state.tab, MainTab::Chat);
        for (id, label) in [
            ("tab-chat", text::TAB_CHAT),
            ("tab-files", text::TAB_FILES),
            ("tab-machines", text::TAB_MACHINES),
            ("tab-diag", text::TAB_DIAGNOSTICS),
        ] {
            assert_label(&rt, id, label);
        }
        let tab_x = ["tab-chat", "tab-files", "tab-machines", "tab-diag"]
            .map(|id| rt.find(id).expect("tab").0);
        assert!(tab_x.windows(2).all(|pair| pair[0] < pair[1]));

        click(&mut rt, "chat-open-join");
        assert!(rt.find("chat-code-input").is_some());
        assert!(rt.find("chat-join-peer").is_some());
        assert!(!rt.state.state.chat.has_live_job());
        click(&mut rt, "chat-join-back");
        click(&mut rt, "chat-serve-peers");
        assert!(matches!(
            rt.state.state.chat.session,
            ChatSessionState::Starting {
                mode: ChatStartMode::ServePeersOnly,
                ..
            }
        ));

        let mut rt = test_runtime(AppState::demo_main(true), true);
        click(&mut rt, "chat-serve-code");
        assert!(matches!(
            rt.state.state.chat.session,
            ChatSessionState::Starting {
                mode: ChatStartMode::ServeCode,
                ..
            }
        ));

        let mut rt = test_runtime(AppState::demo_empty(true), true);
        click(&mut rt, "chat-open-join");
        key(&mut rt, Key::Text("invalid".into()));
        assert_eq!(rt.state.inputs.chat_code.text, "invalid");
        key(&mut rt, Key::Escape);
        assert!(rt.find("chat-open-join").is_some());
        assert!(rt.state.inputs.chat_code.text.is_empty());
    }

    #[test]
    fn machine_menu_joins_the_chosen_peer_and_returns_to_the_active_chat() {
        let mut rt = test_runtime(AppState::demo_main(true), true);
        click(&mut rt, "tab-machines");
        click(&mut rt, "peer-more-1");
        assert!(
            all_visible_texts(&rt)
                .iter()
                .any(|t| t == text::MENU_JOIN_CHAT)
        );
        click(&mut rt, "peer-menu-chat-1");
        assert!(rt.find("chat-join-section").is_some());
        assert_eq!(
            rt.state.state.chat.selected_peer.as_deref(),
            Some("desktop")
        );
        assert!(!rt.state.state.chat.has_live_job());
        click(&mut rt, "chat-code-input");
        key(&mut rt, Key::Text("invalid".into()));
        click(&mut rt, "chat-join-peer");
        let job = rt.state.state.chat.job_id().unwrap();
        assert!(rt.state.inputs.chat_code.text.is_empty());
        click(&mut rt, "tab-machines");
        click(&mut rt, "peer-more-0");
        assert!(
            all_visible_texts(&rt)
                .iter()
                .any(|t| t == text::MENU_RETURN_CHAT)
        );
        click(&mut rt, "peer-menu-chat-0");
        assert_eq!(rt.state.state.chat.job_id(), Some(job));
        assert_eq!(
            rt.state.state.chat.selected_peer.as_deref(),
            Some("desktop")
        );
    }

    #[test]
    fn diagnostics_remind_once_per_test_without_starting_local_servers() {
        use state::{BenchRunState, Diagnostic, Modal, PingRunState};
        let mut rt = test_runtime(AppState::demo_main(true), true);
        click(&mut rt, "tab-diag");
        click(&mut rt, "diag-ping-start");
        assert!(
            matches!(&rt.state.state.modal, Some(Modal::DiagReminder { test: Diagnostic::Ping, peer, .. }) if peer == "nas")
        );
        assert!(matches!(
            rt.state.state.diagnostics.ping_run,
            PingRunState::Idle
        ));
        click(&mut rt, "diag-cancel");
        assert!(rt.state.state.modal.is_none());
        assert!(matches!(
            rt.state.state.diagnostics.ping_run,
            PingRunState::Idle
        ));
        click(&mut rt, "tab-chat");
        click(&mut rt, "tab-diag");
        click(&mut rt, "diag-ping-start");
        assert!(rt.state.state.modal.is_none());
        assert!(matches!(
            rt.state.state.diagnostics.ping_run,
            PingRunState::Running { .. }
        ));

        click(&mut rt, "diag-bench-start");
        assert!(matches!(
            rt.state.state.modal,
            Some(Modal::DiagReminder {
                test: Diagnostic::Bench,
                ..
            })
        ));
        assert!(matches!(
            rt.state.state.diagnostics.bench_run,
            BenchRunState::Idle
        ));
        click(&mut rt, "diag-confirm");
        let BenchRunState::Running { job_id, .. } = rt.state.state.diagnostics.bench_run else {
            panic!("bench client did not start");
        };
        assert!(!rt.state.state.diagnostics.ping_server.is_switch_on());
        assert!(!rt.state.state.diagnostics.bench_server.is_switch_on());
        rt.update(|app, tx| {
            let fx = app.state.on_job_event(
                job_id,
                Event::Finished(Ok(app::Outcome::BenchStopped)),
                0.0,
            );
            app.dispatch(fx, tx);
        });
        rt.frame(1.0 / 60.0);
        click(&mut rt, "diag-bench-start");
        assert!(rt.state.state.modal.is_none());
        assert!(matches!(
            rt.state.state.diagnostics.bench_run,
            BenchRunState::Running { .. }
        ));
    }

    #[test]
    fn diagnostic_confirmation_never_retargets_a_removed_peer() {
        let mut rt = test_runtime(AppState::demo_main(true), true);
        click(&mut rt, "tab-diag");
        click(&mut rt, "diag-bench-start");
        rt.update(|app, _| {
            let remaining = app
                .state
                .peers
                .iter()
                .filter(|peer| peer.name != "nas")
                .cloned()
                .collect();
            app.state.on_peers_refreshed(remaining);
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.state.diagnostics.selected_peer.as_deref(),
            Some("desktop")
        );
        click(&mut rt, "diag-confirm");
        assert!(rt.state.state.modal.is_some());
        assert!(matches!(
            rt.state.state.diagnostics.bench_run,
            state::BenchRunState::Idle
        ));
        click(&mut rt, "diag-cancel");
        assert!(rt.state.state.modal.is_none());
    }

    #[test]
    fn escape_returns_from_fetch_and_transfers() {
        let mut rt = test_runtime(AppState::demo_main(true), true);
        click(&mut rt, "tab-machines");
        click(&mut rt, "peer-fetch-1");
        assert_eq!(rt.state.state.files.source.as_deref(), Some("desktop"));
        assert!(rt.find("fetch-confirm").is_some());
        click(&mut rt, "fetch-peer-option-0");
        key(&mut rt, Key::Escape);
        assert!(rt.find("receive-code-input").is_some());
        click(&mut rt, "transfer-bar");
        assert!(rt.state.state.transfers_open);
        key(&mut rt, Key::Escape);
        assert!(!rt.state.state.transfers_open);
        assert!(rt.find("receive-code-input").is_some());
    }

    #[test]
    fn discard_does_not_remove_kept_data_until_confirmed() {
        let mut rt = test_runtime(AppState::demo_resume(true), true);
        click(&mut rt, "transfer-discard-1");
        assert_eq!(focused_key(&rt).as_deref(), Some("discard-cancel"));
        key(&mut rt, Key::Enter);
        assert!(rt.state.state.modal.is_none());
        assert!(rt.state.state.transfers[0].can_resume());
        click(&mut rt, "transfer-discard-1");
        click(&mut rt, "discard-confirm");
        assert!(matches!(
            rt.state.state.transfers[0].status,
            TransferStatus::Failed {
                discarding: true,
                ..
            }
        ));
    }

    #[test]
    fn inbox_activation_and_leaving_chat_require_confirmation() {
        let mut state = AppState::demo_receive_code(true);
        state.inbox.folder = Some(PathBuf::from("/tmp/inbox"));
        let mut rt = test_runtime(state, true);
        click(&mut rt, "inbox-switch");
        assert!(
            all_visible_texts(&rt)
                .iter()
                .any(|t| t == text::INBOX_CONFIRM_DESCRIPTION)
        );
        assert!(!rt.state.state.inbox.is_switch_on());
        key(&mut rt, Key::Enter);
        assert!(!rt.state.state.inbox.is_switch_on());
        click(&mut rt, "inbox-switch");
        click(&mut rt, "inbox-confirm");
        assert!(rt.state.state.inbox.is_switch_on());

        let mut rt = test_runtime(AppState::demo_chat(true), true);
        let id = rt.state.state.chat.job_id().unwrap();
        click(&mut rt, "chat-leave");
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.state.chat.job_id(), Some(id));
        assert!(rt.state.state.modal.is_none());
        click(&mut rt, "chat-leave");
        click(&mut rt, "chat-leave-confirm");
        rt.update(|app, tx| {
            let fx = app.state.on_job_event(
                id,
                Event::Finished(Ok(app::Outcome::ChatEnded {
                    peer_left: false,
                    undelivered: 0,
                })),
                0.0,
            );
            app.dispatch(fx, tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("chat-open-join").is_some());
        assert!(rt.find("chat-transcript").is_none());
    }

    #[test]
    fn chat_tab_renders_active_session_messages_offers_and_composer_in_both_themes() {
        for dark in [false, true] {
            let mut state = AppState::demo_chat(dark);
            state.theme_override = None;
            let rt = test_runtime(state, dark);
            let texts = all_visible_texts(&rt);
            assert!(texts.iter().any(|t| t == "Paired machine: nas"));
            assert!(texts.iter().any(|t| t == text::CHAT_CONNECTED));
            assert!(
                texts
                    .iter()
                    .any(|t| t.contains("Ready for the release bundle?"))
            );
            assert!(texts.iter().any(|t| t.contains("release-notes.pdf")));
            assert!(texts.iter().any(|t| t.contains("screenshots")));
            assert!(rt.find("chat-panel").is_some());
            assert!(rt.find("chat-transcript").is_some());
            assert!(rt.find("chat-composer").is_some());
            assert!(rt.find("chat-attach-file").is_some());
            assert!(rt.find("chat-attach-folder").is_some());
            assert!(rt.find("chat-send").is_some());
            assert!(rt.find("chat-leave").is_some());
            assert!(rt.find("chat-offer-reveal-1").is_some());
            assert!(rt.find("chat-offer-accept-2").is_some());
            assert!(rt.find("chat-offer-refuse-2").is_some());
        }
    }
}
