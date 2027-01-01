# Spec: desktop app (`iroh-toolbox-gui`)

Status: **implemented on 2026-12-30** (experimental — may change substantially
or be removed in a future release; the command-line tool `iroh-toolbox` remains
the primary supported interface).

An experimental desktop window for everyday uses of iroh-toolbox, built with
[Rune](https://github.com/anomalyco/rune) in a crate of its own. The command
line keeps its behavior, its dependencies and its release archives.

Reading guide:

- [Decisions](#decisions): what was settled for this delivery.
- [Architecture](#architecture) and [application interface](#application-interface):
  what changed in the existing code.
- [Screens](#screens) and [security rules](#security-rules): what the app does.
- [Work plan](#work-plan): the phases and their acceptance criteria.

## Goal

Someone who does not use a terminal can pair two machines, exchange or share
files, hold a private encrypted chat with file offers, and run relay and peer
diagnostics, with the same guarantees as the command line.

| Implemented in the app | Command line equivalent |
| --- | --- |
| See this machine and the paired machines; rename or remove one | `id`, `id rename`, `peers`, `peers rename`, `peers rm` |
| Pair a machine, by creating or typing a code | `pair`, `pair code:` |
| Send a file or folder with a code | `send PATH` |
| Receive with a code (stop, resume, discard) | `receive code:` |
| Send a file or folder to a paired machine | `send PATH peer:NAME` |
| Receive from paired machines while the app is open | `receive --inbox` |
| Share a file or folder for paired machines to fetch on demand | `send PATH --peers-only [--share]`, `receive peer:NAME` |
| Hold a private two-person chat (code or paired) with inline file offers | `chat serve`, `chat connect`, `/send`, `/receive` |
| Check relay registration, ping and benchmark paired machines | `relay check`, `ping serve/connect --peers-only`, `bench serve/connect --peers-only` |

Both programs share the machine identity, the peer book and the wire protocols:
a machine paired in the app is paired for the command line, and either end of a
transfer, chat or diagnostic probe may be the app or the command line.

Still command-line only / not in the app: tunnels (`tunnel tcp`, `tunnel http`),
pipes (`pipe`), `--no-verify`, custom `--max-bytes`, `--hidden`, `--allow`,
custom `--slot` / `--port`, open ticket-based `ping`/`bench` servers,
`id rotate`, `id protect` and `id unprotect`, relay settings on screen, a tray
icon, background reception once the window is closed, automatic updates, mobile
and web builds.

## Decisions

| # | Question | Decision | Reason |
| --- | --- | --- | --- |
| D1 | How does the app reach the existing code? | Through a library in the root package (`iroh_toolbox::app`) | Running the command line and parsing its text breaks at each reworded message and cannot answer terminal prompts |
| D2 | Where does the app live? | `gui/`, a separate package with its own `Cargo.lock`, outside any workspace | Rune never enters the command line's lock file or binary |
| D3 | Does the app include the inbox and peer sharing? | Yes: inbox (off at each launch) plus on-demand peer pull sharing, live chat and paired diagnostics | Covers everyday transfers, chat and connectivity checks without a terminal |
| D4 | Language of the interface | English, all strings in one file (`gui/src/text.rs`) | Matches the command line and the documentation; a translation can follow |
| D5 | Name and stability | `iroh-toolbox-gui` (binary), "iroh-toolbox" (window title), explicitly labeled **experimental and may be removed** | No confusion with the command line in archives and paths; keeps freedom to evolve or drop the GUI |
| D6 | Branch and pull request | One local branch `feat/gui` squashed above `main`, opened as a single pull request only at the maintainer's request | One clean PR and CI run for the whole work |
| D7 | CI, release archives and icons | 3-platform CI in its own workflow, `gui.yml` (`GUI Lint`, `GUI Test`, `Build GUI`), and experimental release archives (`linux-gnu`, `macos-arm64`, `windows-msvc`) that never block a command-line release, in the shared `sha256sums.txt` and attestations; `install.sh`/`install.ps1` stay CLI-only; Windows PE `.rsrc` icon embedded in both `iroh-toolbox.exe` and `iroh-toolbox-gui.exe` | Ships ready-to-run experimental binaries alongside the CLI without modifying the 10 required `main` checks or adding dependencies |

## What was checked

Trials on 2026-12-30, outside the repository, on Linux x86-64 with Rust 1.101.0
and Rune at `c51b4599548910e5e8eb4742754483933c03a315`:

| Check | Result |
| --- | --- |
| Rune and iroh 1.7.0 in one program | Compiles |
| A real 64 MiB iroh transfer between two local endpoints, reported to a Rune view | Test passes |
| Rendering a window to a PNG without a display | Works |
| Root package split into a library and a small binary | `clippy -D warnings` clean; same tests as before: 200 passed and 2 ignored, 53 passed and 35 ignored |
| Separate `gui/` package depending on Rune and that library | Compiles (537 packages in its lock file, against 473 for the command line) |
| `cargo deny` on that package | Passes once `OFL-1.1`, the license of the embedded Inter font, is allowed |

Not checked: a real window on any screen, Windows, macOS, file dialogs, drag and
drop, screen readers, and the size of a release binary.

Facts about Rune that shape this plan:

- The repository was created on 2026-10-22. It has no release and is not on
  crates.io; its README asks to pin a revision of `dev`.
- It moves fast (at least 100 commits in the last week) and takes no pull
  requests: a bug on their side is reported through an issue.
- License MIT, minimum Rust 1.99, the same as this project.
- Its source tree weighs about 490 MB in a shallow clone, which each CI job that
  builds the app would download unless it is cached.

## Architecture

```text
iroh-toolbox/
├── Cargo.toml           package iroh-toolbox: library + command line
├── build.rs             version metadata, Windows 8 MiB stack and PE icon
├── build_win_icon.rs    zero-dependency PE/COFF `.rsrc` icon emitter
├── assets/
│   ├── iroh-toolbox.ico       multi-size Windows icon (16–128 px DIB + 256 px PNG)
│   └── iroh-toolbox-256.png   macOS/Linux runtime app icon
├── src/
│   ├── main.rs          calls iroh_toolbox::cli_main()
│   ├── lib.rs           the modules, cli_main() and `pub mod app`
│   ├── ui.rs            terminal or app, for questions and events
│   ├── app.rs           the only interface the app may use
│   └── …                existing modules, still private
└── gui/
    ├── Cargo.toml       package iroh-toolbox-gui, with an empty [workspace]
    ├── Cargo.lock
    ├── build.rs         GUI version/experimental metadata, Windows 8 MiB stack and PE icon
    ├── deny.toml
    └── src/
        ├── main.rs      window, runtime, wiring, CLI flags (`--config`, `-V`, `--version`, `--help`,
        │                and `--self-test FILE.png`, unlisted, for the archive checks)
        ├── settings.rs  non-secret `gui.toml` preferences
        ├── state.rs     state and its transitions, without Rune or network
        ├── text.rs      every string shown
        ├── errors.rs    failure kinds to messages and actions
        └── view/        one file per screen/tab (`main_screen`, `chat`, `diagnostics`, modals)
```

### Library split

`src/main.rs` becomes `src/lib.rs`, with `fn main` renamed `pub fn cli_main`. The
new `src/main.rs` only calls it. Modules stay private: the public surface is
`cli_main` and `app`.

Unit tests move from the binary to the library. **`cargo test --bin iroh-toolbox`
then runs zero tests and still succeeds**, so every use becomes `--lib`:

| File | Line today |
| --- | --- |
| `mise.toml` | 85 (`test:pairing`, address exposure tests) |
| `.github/workflows/ci.yml` | 119 (the same tests) |
| `CONTRIBUTING.md` | 125 |
| `notes/release-workflow.md` | 93 |
| `notes/rendezvous-exposure.md` | 56 |
| `.agents/skills/release-workflow/SKILL.md` | 81 |

### Separate package

`gui/Cargo.toml` declares its own empty `[workspace]` and depends on
`iroh-toolbox = { path = ".." }`. A shared workspace is rejected because its
single lock file would hold Rune, which every command-line build and CI job
would then have to resolve.

Consequences to handle:

- `gui/Cargo.toml` and `gui/Cargo.lock` track the version of `iroh-toolbox` in
  lockstep with the root package. A release that bumps the version updates both
  manifests and both lock files (`scripts/release-notes.py` and CI enforce this),
  so `--locked` builds and release archives stay consistent. The release commit's
  list of allowed files includes `gui/Cargo.toml` and `gui/Cargo.lock`.
- `.gitignore` ignores `/gui/target/`.
- `build.rs` reads the root `Cargo.lock` for CLI version metadata, while
  `gui/build.rs` writes `iroh-toolbox-gui`'s own version metadata (including its
  experimental status), sets the 8 MiB Windows stack and embeds the PE `.rsrc`
  icon via `build_win_icon.rs`.

### Threads

- **Main thread:** Rune only. No disk, network, lock or passphrase work.
- **Tokio runtime:** multi-threaded and created before the window. It must be
  multi-threaded, because `identity::blocking` uses `block_in_place`.
- **From work to window:** `AppHandle::update` runs a closure on the interface
  thread. It is the only way in.
- **From window to work:** `Toolbox::start`, or the reply handle of a question.

## Application interface

`iroh_toolbox::app` is the only module the app uses. It exposes no iroh type, no
secret key, no machine address and no `clap` type.

```rust
pub struct Toolbox { /* settings, runtime handle */ }

impl Toolbox {
    pub fn open(config: Option<PathBuf>, runtime: Handle) -> Result<Self, Failure>;
    pub async fn machine(&self) -> Result<Machine, Failure>;   // may ask the passphrase
    pub async fn peers(&self) -> Result<Vec<Peer>, Failure>;
    pub async fn rename_machine(&self, name: String) -> Result<(), Failure>;
    pub async fn rename_peer(&self, old: String, new: String) -> Result<(), Failure>;
    pub async fn remove_peer(&self, name: String) -> Result<(), Failure>;
    /// Starts work; `events` is called from runtime threads, in order.
    pub fn start(&self, request: Request, events: impl Fn(Event) + Send + Sync + 'static) -> Job;
    /// Removes the data kept by a stopped reception.
    pub async fn discard(&self, code: &Code, folder: &Path) -> Result<(), Failure>;
    /// Removes the data kept by this process's stopped fetches from a machine.
    pub async fn discard_fetch(&self, peer: &str, folder: &Path) -> Result<(), Failure>;
}

pub enum Request {
    Pair { code: Option<Code> },                  // None creates a code
    SendWithCode { path: PathBuf },
    SendToPeer { path: PathBuf, peer: String },
    ReceiveWithCode { code: Code, folder: PathBuf },
    Inbox { folder: PathBuf },
    OfferToPeers { path: PathBuf, share: bool },
    ReceiveFromPeer { peer: String, folder: PathBuf },
    ChatServe { peers_only: bool },
    ChatConnect { target: ChatTarget },
    RelayCheck,
    PingServe,
    PingConnect { peer: String, count: u32 },
    BenchServe,
    BenchConnect { peer: String, direction: BenchDirection, bytes: u64 },
}

pub struct Job { /* … */ }
impl Job {
    pub fn stop(&self);                           // returns at once; Finished follows
    pub fn send_chat(&self, command: ChatCommand) -> bool; // false once the chat has ended
}

pub enum Event {
    Step(Step),
    Code(Code),                                   // to dictate to the other person
    Progress { done: u64, total: u64 },
    Ask(Question),
    Incoming(Incoming),                           // inbox only, one per transfer
    Warning(Warning),
    Finished(Result<Outcome, Failure>),           // always last, exactly once
}
```

`Code` hides its words from `Debug`, wipes them when dropped, and checks them
with the existing `pairing::check_code` when it is built.

### Steps

Text such as `"registering endpoint"` stays for the terminal. The app receives a
value, never that text:

| `Step` | Source today | Shown as |
| --- | --- | --- |
| `Preparing` | `import` in `files.rs` | Preparing files |
| `Registering` | `registering endpoint` | Connecting to the network |
| `WaitingForPeer` | `serve_one`, `join_with` | Waiting for the other machine |
| `CheckingCode` | `pairing: checking the code` | Checking the code |
| `Connecting` | `connecting to …` | Connecting to NAME |
| `WaitingForTurn` | `Message::Wait` | NAME is receiving another transfer |
| `Transferring` | `sending …`, `receiving and verifying BLAKE3` | Sending / Receiving |
| `Publishing` | `publishing verified files to destination` | Saving files |
| `Reconnecting` | a transfer that lost its connection | Connection lost. Reconnecting… |

`Progress` is sent at most ten times per second and once at the end.

### Questions

Each question carries a reply handle. Dropping it, or ending the job, answers
"cancel": no question can be accepted by default.

| Question | Content | Answer | Replaces |
| --- | --- | --- | --- |
| `Number` | This machine's number, attempts left | Typed text, or cancel | `terminal_numbers` |
| `PeerName` | Why the name cannot be used | Another name, or cancel | `terminal_ask_name` |
| `Replace` | Files to replace, folders to merge | Yes or no | `publication::confirm`, through its existing channel |
| `Passphrase` | Whether the previous one was wrong | Secret text, or cancel | `identity::ask_passphrase` |

**The other machine's number never leaves the core.** `Numbers::theirs` is not in
the event: the app sends the typed text back, and `same_number` compares it with
the same three attempts. The app cannot show or leak the expected number.

### Changes in existing modules

`Settings` gains a `ui: Ui` field, `Ui::Terminal` by default. `Settings` already
reaches most functions concerned, including the inbox tasks that hold a clone. Only
`Progress::new`, `takeover::Watch::new` and `watch_publication` need it as a new
parameter.

| Where | Today | Change |
| --- | --- | --- |
| `pairing::Options::check`, `pair::run` | Refuse without a terminal | Ask `ui` whether it can put questions |
| `pairing::session`: `terminal_confirm` (3 uses), `Setup::terminal` | Terminal prompts | Built from `ui`; the comparison loop is shared |
| `pairing::session`: code display in `send_ticket` and `pair_host` | `note!` | `ui` receives the code; in the app it is never written as text |
| `pair::run` | Parses options, then pairs | Pairing itself moves to a function both use |
| `Progress::new` in `files.rs`, `peer_files.rs`, `pair.rs` | Terminal line | Also sends `Step` and `Progress` to `ui` |
| `files::receive` | Prints the summary, returns `()` | Returns what was published; the terminal prints it |
| `peer_files::Inbox` | `note!` per transfer | Also sends `Incoming` |
| `peer_files::Reason` | Turned into text by `explain` | Becomes a typed error with the same text |
| `publication::Existing` | `output` is private | Read access for the app |
| `identity::ask_passphrase` | `/dev/tty`; refused on Windows | A process-wide provider, set once by the app |
| `takeover::Watch` | `note!` | Also sends `Warning::AddressTaken` |
| `pairing::diagnostics` | `note!` when the code is not visible yet | Also sends `Warning::CodeNotVisible` |

The terminal text must stay byte for byte the same: the existing integration
tests check it.

### Stopping

The command line stops by ending its process. The app keeps running, and iroh
1.7.0 logs an error and aborts ungracefully when an endpoint is dropped without
`close`. Each flow therefore waits for its work **or** the stop request, then
runs the same closing code as today:

- `files::send`, `files::receive_using`, `peer_files::send_to`,
  `peer_files::inbox`, `serve_one`, `join_with`.
- A stopped reception counts as interrupted: verified data is kept, as after
  Ctrl-C.
- If closing takes more than 5 seconds, the task is dropped, which is what Ctrl-C
  does today.

### A process that lives long

| Existing behavior | Effect in the app | Treatment |
| --- | --- | --- |
| `identity::DECRYPTED` keeps the opened machine key | A protected key stays in memory until the app closes | Same as a running server; documented |
| `lock_slot` reserves a slot per process | The inbox of the app and `receive --inbox` exclude each other | Dedicated message |
| `note!` writes to stderr, which can panic on a closed pipe | The app could crash when launched from a closed terminal | `Toolbox::open` captures notes with the existing `progress::attach_console`, into a bounded in-memory log |
| `takeover::install` sets the global `tracing` subscriber | Would be lost if the app installed another one | The app installs none |
| `PeerBook` is locked while a pairing asks for a name | Renaming a machine would wait | Rename and remove are disabled during a pairing |

### Limits

The app uses the command line's default values and shows no setting for them:

| Limit | Value |
| --- | --- |
| Words in a code | 6 |
| Pairing, both numbers included | 300 seconds |
| One transfer | 3600 seconds; a reception then keeps its data |
| Size of a reception with a code | 10 GiB |
| Size of an offer to the inbox | 1 GiB |
| Names starting with a dot | Refused |
| Jobs at once | One pairing, one inbox, any number of transfers |

### Failures

`Failure { kind, details }`. `kind` selects the message and the action offered.
`details` is the existing error text, passed through `Settings::redact`, shown
under "Details" and never interpreted.

| Kind | Message | Action |
| --- | --- | --- |
| `NoAnswer` | No machine answered with this code. Check the words, and that the other machine is still waiting. | Try again, with the typed words given back |
| `WrongCode` | The codes do not match. A code works only once. | New code |
| `CodeExpired` | Nobody used the code in time. Create a new one. | New code |
| `CodeMismatch` | The other machine used this code for another action, or runs an incompatible version. | New code |
| `NumberRefused` | The numbers did not match. Nothing was shared. | Start again |
| `NumberSkipped` | The other machine skips the number check. Create a new code there, without `--no-verify`. | Try again |
| `OtherStopped` | The other person stopped before the check was complete. | Start again |
| `PairingInterrupted` | The check took too long or the connection was lost. | Start again |
| `NamesRefused` | Nothing was saved: hidden or unsafe names. Ask the sender to rename or archive. | None |
| `NotReceived` | The other machine stopped without keeping the files. | Send again |
| `SenderStopped` | The other person stopped sending. Nothing was saved. Ask them to send again with a new code. | New code |
| `TooLarge` | This is larger than the 10 GiB the app accepts. Ask the sender to split it. | Use the command line |
| `PeerNotReceiving` | NAME is not receiving. Turn on reception there, or send with a code. | Send with a code |
| `PeerRefused(reason)` | One sentence per reason: too large, already there, unsafe names, hidden names, busy | Depends on the reason |
| `NotPaired` | NAME no longer recognizes this machine. Pair again. | Pair |
| `Lost` | The connection was lost. SIZE is kept. | Resume |
| `OutcomeUnknown` | The connection was lost before NAME confirmed. Check on NAME. | Send again |
| `Destination` | The folder cannot be written, or an item is in the way. | Change folder |
| `DestinationCodeUsed` | Nothing was saved, and this code has been used. Choose another folder if needed, then ask for a new code. | New code |
| `TimedOut` | The transfer took more than one hour, the app's limit. SIZE is kept, or: send less at a time, or use the command line. | Resume, or Try again |
| `SlotBusy` | Another iroh-toolbox is already receiving on this machine. | Try again |
| `Passphrase` | Wrong passphrase. | Try again |
| `Offline` | No relay can be reached. Check the network. | Try again |
| `Stopped` | Stopped. | Resume, if data was kept |
| `Other` | Something went wrong. | Copy details |

Existing error text often names an option (`--max-bytes`, `--force`). It may
appear in the details, never in the main message.

## Screens

One window, 720 × 560, minimum 480 × 420. The tabs are **Chat**, **Files**,
**Machines** and **Diag**, in that order. Chat opens first. Light and dark
follow the system.
Windows release builds use `#![windows_subsystem = "windows"]` with an embedded
PE icon (`rune::set_app_icon_resource(1)`); macOS and Linux set the runtime
Dock/window icon via `rune::set_app_icon` from `assets/iroh-toolbox-256.png`.

### Main

The header identifies this machine. The tab bar and **Transfers** stay
available while the selected section scrolls. Transfers shows running and
completed jobs. Back returns to the previous section. The confirmation number
remains visible across sections until the other person has entered it.

### Machines

The local machine shows its name, key, protection and relay. Paired machines
show their names, keys and pairing dates without implying that they are online.
Send and Fetch preselect a machine. The menu provides chat access, Rename and
Remove. Removal asks for confirmation and explains that open sessions continue
while the next connection will be refused.

### Send

1. Open **Files → Send** and drop one item or choose a file or folder.
   Separate file and folder buttons work on all platforms. Multiple drops
   are refused.
2. Select **One-time code** or a paired machine. Changing the recipient or
   switching between Send and Share preserves the selected path.
3. **Create code** or **Send to NAME** starts the job. The code card shows
   the six words, Copy, remaining time and the command-line equivalent.
4. For a code transfer, both people answer the [number question](#number-question).
5. The Transfers view follows the job. Code senders see “Sent. The other
   machine checks the files.” Only paired sends can confirm receipt by name.

### Receive with a code

1. **Files → Receive** shows a field for the words. Pasting `code:` or extra spaces is accepted. The words
   are checked before any connection.
2. The destination folder, the last one used, with "Change…".
3. **Continue** starts the number check, followed by the transfer.
4. If items exist: the list to replace or merge, "Replace" and "Cancel". "Cancel"
   is the default button.
5. End: "Received photos — 12 files, 8.0 MiB, verified", with "Show in folder".

A stopped or interrupted reception, by code or by fetch, stays in the list with
"Resume" and "Discard" and cannot be dismissed before one of them is chosen.
"Resume" repeats the same request. "Discard" asks for confirmation with Cancel
selected. For a fetch this covers all partial downloads kept in this process
for the same machine name and folder, including reused names. All affected
cards reflect the result. Closing the app
forgets the code; the kept data then stays, as after an interrupted command, and
typing the same code with the same folder resumes it.

### Pair

**Machines → Pair a machine** offers "Create a code" or "Type a code",
followed by the number question, then the name of the other
machine if it is already taken. End: "Paired with nas". If the other machine did
not confirm, a warning asks to pair again or remove it, as the command line does.

### Number question

```text
┌───────────────────────────────────────────────┐
│  Check that you are talking to the right one  │
│                                               │
│  Read this number aloud:     418 052          │
│  Type the number they read:  [       ]        │
│                                               │
│  2 attempts left       [ Cancel ]  [ Check ]  │
└───────────────────────────────────────────────┘
```

- It says which operation it belongs to.
- "Check" and Enter work only with six digits: an incomplete number costs no
  attempt.
- After "Check", this machine's number stays pinned above every tab until the
  check ends, since the other person may not have heard it yet.
- The app offers no way to skip it. `--no-verify` stays a command-line choice, and
  the app then cannot join that transfer: it says so.

### Receive from my machines

- **Files → Receive → Allow incoming files from my machines** starts off. Turning it on asks for a folder the first time.
- Same rules as `receive --inbox`: every paired machine, one transfer at a time,
  1 GiB per offer, never replaces, refuses names starting with a dot.
- The line shows the state: off, starting, "Waiting, saving to FOLDER", receiving,
  or an error with "Try again".
- An address-takeover warning stays visible until dismissed, with the remedy.

### Share and fetch

**Files → Share** offers **One download** (`OfferToPeers { share: false }`)
and **Until I stop sharing** (`OfferToPeers { share: true }`). **Start sharing**
publishes the selected item. **Files → Receive → Fetch from a paired machine**
and the machine's **Fetch…** shortcut both show the source and destination for
confirmation before starting `ReceiveFromPeer`.

### Chat

**Open for paired machines** accepts paired machines only. **Create one-time
code** also lets a guest join after a mandatory six-digit confirmation. The
chat continues to wait for paired machines when the code ends
(`Warning::CodeEnded`). **Join existing chat** offers a paired machine or a
code. One person can join at a time. Plain-text messages stay in memory and
out of logs. Inline file offers require an explicit destination and replacement
confirmation. Leaving or quitting sends a clean goodbye. Unread messages
are counted while any other view is open.

### Diag

The local server column contains independent **Ping server** and **Bench
server** switches. Both start off and allow paired machines only. The client
column selects a machine and offers separate Ping and Bench rows with
settings and results. The first click on each test per session reminds the
user to enable the matching server on the target and keep that app open.
The client starts only after confirmation and leaves local switches alone.
The relay registration check runs independently.

### Quitting

Without a running operation, the window closes (silently stopping an idle inbox
or idle diagnostic servers). Otherwise it names what is running: "2 transfers are
running. Stop them and quit?", or the pairing, the share or the chat. This dialog
hides an open question; staying shows the question again with what was typed. On
confirmation the app stops every job, waits at most 5 seconds, then closes.

### Keyboard and accessibility

- Every control is reachable with Tab and has a name for screen readers.
- Escape cancels a question; Enter never triggers a destructive choice.
- Progress and results are announced, not only colored.
- Text contrast is checked in both themes with Rune's `text_short_of_floor`; the
  edges of buttons, fields, switches and the drop area reach 3:1.
- Starting a transfer opens Transfers and scrolls the new job into view.

## Security rules

1. The app adds no protocol, no option and no weaker path. It authenticates
   nobody by itself: the core decides.
2. The number question cannot be skipped, answered by default, or shown with the
   expected number.
3. Codes, numbers and passphrases never reach the log, the details of a failure, a
   window title, a file or a notification.
4. "Copy" uses `Tx::copy_secret`, which clears the clipboard after two minutes if
   it still holds the code.
5. The passphrase uses Rune's `SecretInput`, then moves into `Zeroizing`. Copies
   made by the renderer or the system are outside this guarantee; the
   documentation says so.
6. Names received from another machine go through `safe_text` before display, and
   are shown as plain text, never as Markdown or links.
7. "Show in folder" reveals the item. The app never opens a received file.
8. The app writes only through the existing publication code, and never replaces a
   file without the question.
9. The app makes no connection other than iroh's: no telemetry, no update check,
   no remote font or image.
10. Rune is a large and recent dependency that runs with the user's rights and next
    to the machine key. This is the main added risk. It is why the app is a
    separate program, and why the command line never contains Rune.

## Rune

```toml
[dependencies]
iroh-toolbox = { path = ".." }
rune = { git = "https://github.com/anomalyco/rune", rev = "…", features = ["native-file-dialog"] }
rune-kit = { git = "https://github.com/anomalyco/rune", rev = "…", default-features = false, features = ["menu"] }
```

Both lines carry the same URL and revision, as Rune requires. `gui/deny.toml`
starts from the root file and adds the license `OFL-1.1` and this one Git source.

| Need | Rune function, found in the pinned revision |
| --- | --- |
| Update from another thread | `App::handle`, `AppHandle::update` |
| Dialogs | `Tx::open_file`, `Tx::open_folder` |
| Drop | `El::on_drop_files`, `El::accepts_drag`, `El::on_drop_hover` |
| Show a received item | `Tx::reveal_path` |
| Clipboard | `Tx::copy_secret`, `Tx::copy` |
| Passphrase | `SecretInput`, `secret_input` |
| Closing | `App::on_close_request`, `CloseResponse::Defer` |
| Tests without a screen | `App::headless_runtime`, `--snap` |
| Components | `rune_kit`: `Button`, `Card`, `Badge`, `Progress`, `Dialog`, `Switch`, `Menu` |

Rules:

- Only `gui/src/view/` and `gui/src/main.rs` import Rune. `state.rs`, `errors.rs`
  and `text.rs` do not, so that another toolkit could replace it.
- The revision changes only in a commit of its own, after reading Rune's changelog,
  running the app's tests and opening the window on one real system.

**Way out.** If Rune blocks the project (a serious bug without an answer, an
abandoned project, an unsupported system), the library, the `app` module, the
state and its tests remain. Only the views are rewritten.

System needs, from Rune's documentation and not yet verified: on Linux,
`libxkbcommon` and `libwayland-client` (or `libxcb` and `libxkbcommon-x11`) at
run time and an XDG desktop portal for file dialogs. A static musl binary cannot open a window, so the Linux app needs a
glibc build, unlike the command line.

## Settings and files

- The app reads the same configuration as the command line: `IROH_TOOLBOX_CONFIG`,
  `IROH_TOOLBOX_RELAY`, `IROH_TOOLBOX_TOKEN` and `IROH_TOOLBOX_TIMEOUT`.
- A program started from the desktop often lacks the shell's variables, so
  `iroh-toolbox-gui --config FILE` exists too. Without configuration, public relays
  are used. The app shows which relay it uses.
- One new file, `gui.toml`, next to the identity: last destination folder and window
  size. It holds no secret. If it is damaged, the app ignores it and says nothing.
- First destination proposed: the user's downloads folder if it exists (on Linux,
  the one named in `user-dirs.dirs`), otherwise the app asks.

## Tests and acceptance

**Library**

- The existing suites pass unchanged, except for `--bin` becoming `--lib`.
- Each question: accepted, refused, reply dropped, job stopped while it is open.
- Number: the `Number` event does not contain the other number; three errors end
  the pairing.
- Stopping at each step closes the endpoints, publishes nothing, and leaves
  resumable data only after a download began.
- `Finished` is always sent, once, and last.
- No code, number, passphrase or relay token in the captured log or in the details
  of any failure.

**App and command line together**, through the local relay
(`IROH_TEST_RELAY_BINARY`, like the existing scenarios), with separate
`IROH_TOOLBOX_HOME` directories. That variable applies to a whole process, so each
scenario runs the `app` side in its own process, facing the real command line. The
number question needs a pseudo-terminal on the command-line side, so these
scenarios run on Linux and macOS only, like today's:

- pairing in both directions;
- sending and receiving with a code in both directions;
- sending to a paired machine in both directions;
- resuming after a stop, refusing a wrong code, refusing an existing item.

**App without a screen**

- `state.rs`: every transition, including events that arrive after a stop.
- One test per screen and per failure kind: expected text, names for screen
  readers, focus order, Escape and Enter.
- Images are produced for human review. They are not compared automatically, since
  rendering differs between machines.

**By hand, before a public delivery**

On Linux Wayland, Linux X11, Windows and macOS: open the window, both dialogs, drag
and drop, copy, dark theme, screen reader, sleep and wake during a transfer, and
closing during a transfer.

## Work plan

Each phase ends with its checks passing and one signed local commit. No push, pull
request or CI run without the maintainer's request.

### Phase 1: library split

- Create `src/lib.rs` and the small `src/main.rs`; change the six `--bin` uses.
- Done when: `mise run lint`, `mise run test`, `mise run lint:msrv` and
  `mise run docs:check` pass; the test counts are the same as before; the address
  exposure tests really run (2 tests, not 0).

### Phase 2: application interface

- Add `ui.rs`, then `app.rs`, in this order: questions, events, stopping, failures.
- Done when: the library tests above pass; the relay, pairing, slot and terminal
  scenarios pass (`test:relay`, `test:pairing`, `test:slots`, `test:pty`); the
  command line's text is unchanged.
- This is the largest and most sensitive phase: it touches pairing. It gets a
  security review before phase 3.

### Phase 3: first window

- Create `gui/` with its lock file, `deny.toml` and the `mise` tasks `gui:run`,
  `gui:test`, `gui:lint` and `gui:snap`.
- Main screen in read-only form: this machine, the paired machines, the passphrase.
- **Decision point:** the maintainer opens the window on a real system. If Rune is
  not good enough, stop here; phases 1 and 2 remain useful.

### Phase 4: codes

- Pair, send with a code, receive with a code, number question, replacement, stop,
  resume, discard.
- Done when: the app and command-line scenarios with codes pass in both directions.

### Phase 5: paired machines

- Send to a machine, inbox, takeover warning, rename, remove, quitting.
- Done when: the remaining scenarios and screen tests pass.
- Documentation: a guide `docs/guides/desktop-app.md`, the security page, and the
  draft `notes/changelog-0.5.0.md`.
- The work can then become the single pull request. The ten required checks cover
  the library and the command line, **not the app**.

### Phase 6: CI, archives and icons (implemented)

- Dedicated CI jobs (`GUI Lint`, `GUI Test` on Linux/macOS/Windows, and
  `Build GUI` on `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin` with
  `MACOSX_DEPLOYMENT_TARGET=13.0`, and `x86_64-pc-windows-msvc`), leaving all
  10 required checks of the `main` ruleset unchanged. The jobs live in
  `.github/workflows/gui.yml`. The Linux archive is cross-built with
  cargo-zigbuild for glibc 2.28.
- Experimental archives (`iroh-toolbox-gui-vX.Y.Z-<target>.{tar.gz,zip}`)
  packaged by `scripts/package-release.py --gui` with `QUICKSTART-GUI.txt`
  (explicitly stating experimental / may-be-removed status), `LICENSE.txt`,
  `NOTICE.txt`, `THIRD-PARTY.txt` and `BUILD.json`, verified by `scripts/smoke-archive.py --gui`,
  listed in the shared `iroh-toolbox-vX.Y.Z-sha256sums.txt` manifest and
  attested by `actions/attest-build-provenance`. `install.sh` and `install.ps1`
  remain CLI-only.
- The archive check draws the main screen with the hidden `--self-test` option;
  no automated test opens a real window. In a release,
  `scripts/collect-release.py` leaves out missing or invalid desktop app archives
  with a warning; the command-line archives stay required.
- Multi-resolution Windows icon (`assets/iroh-toolbox.ico`, generated from
  `docs/assets/mark.svg`) embedded as PE `.rsrc` (`RT_GROUP_ICON` ID 1 +
  `RT_ICON`) into both `iroh-toolbox.exe` and `iroh-toolbox-gui.exe` via
  `build_win_icon.rs` and verified by `smoke-archive.py`'s PE icon validator.
- Unsigned/unnotarized macOS and Windows handling is documented in
  `docs/guides/desktop-app.md` and `docs/distribution/QUICKSTART-GUI.txt`.

## Risks

| Risk | Effect | Answer |
| --- | --- | --- |
| Rune changes or stops | Regular adaptation, or a dead end | Pinned revision, isolated views, experimental/may-be-removed status |
| A regression in pairing during phase 2 | Weaker security of the command line too | Unchanged text and tests, security review, no protocol change |
| GUI breakage across platforms | Silent regressions | `GUI Lint`, `GUI Test` and `Build GUI` in CI across Linux, macOS and Windows |
| Build size: several gigabytes per build directory | Full disk | Shared settings without debug information; `cargo clean` documented |
| Two programs to maintain | More work per release | Lockstep version checks in CI and `release-notes.py`; no protocol exists only in the app |

## Later

In probable order: macOS notarization and Windows Authenticode signing (if the
GUI graduates beyond experimental), relay settings on screen, notifications when
a file arrives, choosing which machines may send, tunnels, reception with the
window closed, translation.
