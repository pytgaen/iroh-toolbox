## [0.5.0] — YYYY-MM-DD

An **experimental** desktop app (`iroh-toolbox-gui`) brings everyday machine
pairing, file transfers, peer-to-peer sharing, live encrypted chat with inline
file offers, and relay/peer diagnostics into a single window built on the shared
core library, with CI builds and prebuilt release archives for Linux, macOS and
Windows. The GUI is experimental and may change substantially or be removed in a
future release; the `iroh-toolbox` command line remains the primary supported
interface.

### Notable changes

- **cli:** `iroh-toolbox setup completion <shell>` replaces
  `iroh-toolbox completions <shell>`. Update the command in your shell's
  profile and open a new terminal. The shell names and scripts are unchanged.

### Features

- **lib:** split the root crate into the `iroh_toolbox` library and a thin CLI
  wrapper, and add a structured `iroh_toolbox::app` interface with typed
  requests (pairing, code and inbox transfers, peer-to-peer sharing, live chat
  and inline file offers, relay check, paired-machine ping and throughput
  benchmarks), ordered events, interactive questions (`Number`, `PeerName`,
  `Replace`, `Passphrase`), cooperative stopping and redacted bounded log
  capture. Failures say what happened (expired code, wrong action, refused names,
  the other person stopping, files not kept) instead of a generic error, a lost
  connection is reported while it is retried, and an interrupted fetch can be
  resumed or discarded. On the command line, a failed pairing may wait up to
  half a second to report the other machine's exact reason.
- **gui:** add an experimental standalone desktop app in `gui/`
  (`iroh-toolbox-gui`) built with Rune, isolated from the CLI's `Cargo.lock`
  and dependencies. A persistent **Transfers** bar opens active jobs and
  session history from every tab. Confirmation numbers stay visible across
  tabs until the other person has typed them.
  - **Chat** opens first. Host a paired-only chat, create a one-time guest
    code or join an existing chat. Private two-person conversations have
    unread counts, reconnection status and inline file offers. Messages stay
    in memory and out of logs.
  - **Files** separates Send, Receive and Share. Choose a file or folder once
    and confirm the recipient before sending. Use a code, send to a paired
    inbox or share for one or repeated downloads. The inbox starts off.
    Receptions support replacement confirmation, resume, discard and
    **Show in folder**. Unanswered codes can be corrected.
  - **Machines** groups pairing, rename, removal and paired-machine
    shortcuts. Pairing and code transfers require six-digit confirmation.
  - **Diag** separates local Ping and Bench servers from client tests.
    The first click on each test reminds you which server to enable on the
    remote machine. Relay checks run independently.
  - **Windows and icons:** embed the project icon (generated from
    `docs/assets/mark.svg`) into both `iroh-toolbox.exe` and
    `iroh-toolbox-gui.exe` via a zero-dependency PE/COFF resource writer
    (compatible with MSVC and GNU/Zig), set the runtime window/Dock icon in
    `iroh-toolbox-gui`, compile Windows release GUI builds with the Windows GUI
    subsystem and an 8 MiB main-thread stack, and fix a Windows-only
    unused-import warning in `src/identity.rs`.
- **release:** add GitHub Actions CI checks (`GUI Lint`, `GUI Test`, and
  `Build GUI` for `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin` and
  `x86_64-pc-windows-msvc`), `--gui` packaging and archive smoke verification,
  `gui/Cargo.toml` version sync validation, and publication of the three
  experimental GUI archives in the shared SHA-256 manifest and provenance
  attestations (while keeping `install.sh` and `install.ps1` CLI-only). The
  desktop app has its own workflow (`gui.yml`) and never blocks a command-line
  release: an archive that fails is left out, with a warning in the release
  notes. Its Linux archive needs glibc 2.28 or newer and its macOS archive
  macOS 13 or later. Archives include `THIRD-PARTY.txt` (Rune, MIT; Inter fonts,
  OFL 1.1), and their check draws the main screen.
- **deps:** update netdev to 0.48.2, reqwest to 0.13.6 and tower-http to 0.7.1 in
  the command line, and check that both lock files agree.

### Fixes

- **receive:** files already saved from a paired machine are no longer reported
  as an error when the sender leaves before hearing the result.
- **send:** a sender no longer waits for a receiver that was interrupted once it
  held everything: the resumed reception tells it that the files are saved.

### Documentation

- **gui:** add the experimental desktop app guide
  (`docs/guides/desktop-app.md`) and offline `QUICKSTART-GUI.txt` with explicit
  experimental/may-be-removed notices, 3-platform download instructions, Linux,
  macOS and Windows notes, and all tabs and workflows; update
  `docs/guides/installation.md`, `README.md`, `docs/reference/security.md` and
  `notes/release-workflow.md`.

### Known limitations

- `iroh-toolbox-gui` is **experimental** and **may be removed in a future
  release**. Install scripts (`install.sh` / `install.ps1`) install only the
  command-line tool (`iroh-toolbox`).
- Tunnels (`tunnel tcp`, `tunnel http`), pipes, `--no-verify`, custom
  `--max-bytes`, `--hidden`, `--allow`, custom slots/ports, open ticket-based
  ping/bench servers and key protection commands remain command-line workflows.
