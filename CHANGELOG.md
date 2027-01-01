# Changelog

Notable published changes to iroh-toolbox are recorded here.

## [0.5.0] — 2027-01-01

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
  To keep the dependency versions tested in PR #9, the CLI updates to
  `anyhow` 1.0.106 and `serde_json` 1.0.158 are deferred to a separate PR.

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

## [0.4.0] — 2026-12-29

Chats now take multi-line messages, typed or pasted, and the Tab key completes
commands and the names of your paired machines.

### Features

- **chat:** interactive chats now compose and paste multi-line messages as one
  message, keeping indentation (spaces and tabs, shown at 4-column stops) and
  never running slash commands on messages of several lines; a `/command` pasted
  alone with its line break still runs. `Shift+Enter` (on terminals supporting
  the Kitty keyboard protocol), `Alt+Enter` and `Ctrl+J` insert a new line;
  bracketed paste keeps pasted blocks in the editor on Linux and macOS;
  continuation lines render after `│` aligned under `>`, in redirected output
  too. The text message limit increases from 4 KiB to 128 KiB (1 MiB frame
  limit). A peer still on 0.3.0 ends the chat on a message over 4 KiB: update
  both machines to send longer ones.
- **completions:** `iroh-toolbox completions bash|zsh|fish|powershell` prints a
  script to load from the shell's profile. Tab then completes commands, options,
  their fixed values and paths, with folders only where a folder is expected.
  Paired machines are offered as `peer:NAME` by `send`, `receive` and every
  `connect` command, and by name for `--allow`, `peers rename` and `peers rm`.
  Candidates come from the installed executable and the current peer book, read
  locally: Tab uses no network, and never offers the words of a code or the
  slots of another machine.

### Documentation

- **install:** set up completion for each shell, the Bash 3.2 of macOS included.

### Dependencies

- `iroh` 1.7.0 and `iroh-blobs` 0.105.0, with `iroh-relay` 1.7.0 as the reference
  relay and in the private relay guide. Connections between two updated machines
  prefer a post-quantum key exchange (X25519MLKEM768). A private relay still on
  1.4.1 and machines still on 0.3.0 keep working; updating the relay is
  recommended for its fixes.
- `walkdir` 3.1.1, which no longer follows a symbolic link that replaces a folder
  while it is being read, `reedline` 0.54.0, `tokio` 1.55.1,
  `curve25519-dalek` 5.1.1, `libc` 0.2.192 and every compatible update of the
  indirect dependencies.
- `spake2` 0.5.0-pre.0, a prerelease pinned to an exact version: it removes the
  last use of `curve25519-dalek` 4 (RUSTSEC-2026-0620, not reachable on stable
  Rust). Codes still pair with machines on 0.3.0; see the updated
  [review](https://github.com/pytgaen/iroh-toolbox/blob/main/notes/spake2-review.md).
- Build tools: Rust 1.101.0, Zig 0.17.1, cargo-zigbuild 0.25.1, uv 0.14.0,
  cargo-deny 0.22.3, cargo-outdated 0.20.0 and Zensical 0.1.8, with the current
  releases of the CI actions. Building from source still needs Rust 1.99. The
  private relay guide uses Caddy 2.11.9.
- Add `clap_complete` 4.6.12, pinned to an exact version because its completion
  engine is still marked unstable.
- Deferred: the replacement of `chrono`, unmaintained but without a known flaw
  (RUSTSEC-2026-0543), by `jiff`.

## [0.3.0] — 2026-12-18

A native build for Macs with Apple silicon, installed by the same script as on
Linux.

### Features

- **install:** releases include
  `iroh-toolbox-vX.Y.Z-aarch64-apple-darwin.tar.gz` for macOS 11 or later on
  Apple silicon, with the same offline quick start, build provenance and
  attestation as the Linux and Windows archives. `install.sh` installs it on
  these Macs, also from a terminal running under Rosetta, and still explains
  that Intel Macs need a source build.

### Bug Fixes

- **pipe:** a client turned away by a busy pipe, bench or chat server always
  gets the "already serving another client" (or "chat session with another
  participant") message; it sometimes exited successfully with no output.

### Documentation

- **install:** verify and install the macOS archive by hand with `shasum`, and
  remove the quarantine mark that a browser download leaves on the executable.

### Housekeeping

- **ci:** tests, the private-relay, pairing and slot scenarios, and the
  extracted-archive and install-script smoke checks now also run on Apple
  silicon runners. The macOS build targets macOS 11 and checks the executable's
  architecture and minimum version.

### Dependencies

- Compatible updates of every dependency, among them `serde_json` 1.0.157
  (RUSTSEC-2026-0649, 0650 and 0659) and `curve25519-dalek` 5.1.0
  (RUSTSEC-2026-0620), and the replacement of yanked `serde`, `sha2` and
  `pin-project-lite` versions.
- `spake2` 0.4.0 still uses `curve25519-dalek` 4.1.3, reported by
  RUSTSEC-2026-0620. Its faulty AVX-512 backend only exists in nightly builds
  and this project builds on stable Rust; the advisory is ignored for that
  path until a stable `spake2` moves to 5.1.
- Deferred: `iroh` 1.7.0 and `iroh-blobs` 0.105.0, pinned exactly and moving
  together with the reference `iroh-relay`, and `walkdir` 3.1.1, a major
  version. Each needs its own change.

### Known limitations

- The macOS executable is ad-hoc signed but not notarized. The install script
  and `curl` downloads are unaffected; a copy downloaded with a browser needs
  `xattr -d com.apple.quarantine` before macOS runs it.
- Intel Macs have no prebuilt archive: build from source.

## [0.2.0] — 2026-11-26

Clearer pairing failures, traffic reports with `/stats` and `--stats`, and a
chat that can keep what you type and answer file offers from a form.

### Features

- **pairing:** explain why a code finds nobody. A timeout now tells to compare
  the `Commit` line of `iroh-toolbox --version` on both machines and ends with
  the last failed attempt; with `-v`, both machines show the rendezvous endpoint
  and the joining one shows why each attempt failed. The creating machine warns
  when its code's address is not readable on `dns.iroh.link` after 10 seconds.
- **chat:** keep the lines you type across chats. With `--history`, or
  `IROH_TOOLBOX_CHAT_HISTORY=on` as a lasting default, ↑ recalls the last 100
  lines typed in earlier chats; `--no-history` overrides the variable. They go
  to `chat_history` in the configuration directory, mode 0600: your own lines
  and commands only, never the other participant's. As in shells, a line typed
  after a space is not kept. Off by default: chat still writes nothing to disk
  unless asked.
- **chat:** `/stats` shows what the chat has exchanged since it started, file
  transfers and reconnections included: bytes on the wire, split between the
  direct path and the relay, the current route with its round-trip time,
  packet loss and route changes. The chat also tells when its connection
  switches route, as in `Route: now direct (UDP), 1.8 s after connecting`.
- **stats:** `--stats` and `--stats-json` on `send`, `receive`, `chat`, `pipe`,
  `tunnel`, `ping` and `bench` report the same traffic on stderr when the
  command ends, or at Ctrl+C. Servers and tunnels add a line per closed
  connection. Only the connections that carry the command's data count, from
  their start: neither pairing nor refused connections.
- **chat:** `--auto-cmd` answers file offers from a form instead of typing
  `/receive`: a destination field (`.` by default), a `--force` box (unticked)
  and `accept`/`refuse` buttons. Messages keep arriving above the form, the line
  being typed comes back after it, and Esc leaves the offer pending. It needs an
  interactive terminal.

### Bug Fixes

- **chat:** a line typed after a space is sent without the leading spaces; it
  was silently dropped.

### Documentation

- **troubleshooting:** add "Both machines wait, then the pairing times out".

### Dependencies

- Compatible updates of `anyhow`, `clap`, `hyper`, `sha2`, `toml`, `url`,
  `walkdir` and `zeroize`; `url` 2.5.9 fixes RUSTSEC-2026-0592.
- Deferred: `iroh` 1.5.0 and `iroh-blobs` 0.105.0. Both are pinned exactly and
  move together with the reference `iroh-relay`, in their own change.
- `chrono` is reported unmaintained (RUSTSEC-2026-0543), with no known flaw;
  it stays until its replacement with the `iroh` 1.5 update.

## [0.1.0] — 2026-11-11

First public release: one native executable for Linux and Windows that
sends files, chats and reaches TCP services between two machines over
[iroh](https://iroh.computer), without a server of your own.

### Highlights

- **Files and chat with a one-use code** — Send a folder, start a private
  conversation and accept file offers from one native executable; only the
  machine that types the code is served, after both people compared a 6-digit
  confirmation number.
- **Pair once, then no more codes** — `pair` links two machines with a code and
  a mandatory confirmation number. Paired machines push files to an inbox, fetch
  what another offers or shares, and chat by name; tunnels and pipes serve only
  the machines named by `--allow` (or `all`), other servers can narrow who they
  accept with it, and `peers rm` cuts a machine off.
- **Remote services for paired machines only** — Reach HTTP, SSH and other TCP
  services through a local port with `peer:NAME/SLOT`, or browse a folder or
  static site without a web server, over public relays, a relay you control or,
  once paired, direct addresses without any relay.

### Features

- **codes:** type a code outside the process list: `receive` (no target),
  `receive code:`, `chat connect code:` and `pair code:` ask `Code:` on the
  terminal with echo off, and the printed hints use this form. `code:WORDS` still
  works but is visible to other local users while the command runs. The code
  itself is shown on stderr as `Code: WORDS`; stdout carries it alone for scripts.
- **files:** `send PATH` shares a file or folder as a native iroh-blobs
  collection and prints a one-use code of six EFF words; `receive code:WORDS`
  downloads it, verifies BLAKE3 and publishes it only once complete. There is no
  ticket mode. Payloads are limited to 10 GiB by default (`--max-bytes`). An
  interrupted reception resumes when the same `receive` command runs again while
  the sender is still running; it pairs nothing again, so it asks for no
  confirmation number and needs no terminal. The final line names what was published, its
  absolute path, size, file count, duration and, from 1 MiB, the rate.
- **files:** existing names trigger a question before any download; `--force`
  replaces files and merges folders, `--no-replace` always refuses. Replacements
  keep backups and roll back on errors, and files changed during the download
  are never overwritten.
- **files:** a received top-level name starting with a dot (`.bashrc`, `.ssh/`)
  is refused before download unless the receiver passes `--hidden`
  (`/receive --hidden` in a chat), so a sender cannot add startup files or keys
  to a home directory. Such names inside a received folder are accepted.
- **files:** `receive --inbox` receives what paired machines push with
  `send PATH peer:NAME[/SLOT]`, one transfer at a time (other senders wait and
  are told so), until Ctrl-C, or `--once` for a single successful transfer. An
  inbox never replaces or merges: other contents under existing names are
  refused, identical files are recognized and left untouched. An inbox accepts
  at most 1 GiB per offer by default, because paired machines fill it
  unattended (`--max-bytes` raises it); code receptions and `receive peer:NAME`
  keep 10 GiB. An interrupted send
  resumes when it is sent again.
- **files:** `send PATH --peers-only` offers files to the first paired machine
  that runs `receive peer:NAME`, which alone may resume; `--share` keeps a
  snapshot available to every receiver until Ctrl-C, up to 8 at once, with one
  result line per receiver. `--allow NAME` narrows it and implies
  `--peers-only`. Resumption is bound to the machine, the offer and the
  destination.
- **codes:** SPAKE2 authenticates both machines without any mailbox server and
  only the machine that typed the code is served. The first three words locate
  the creator and the rest form the password; `--code-words` lengthens the
  password only. By default, each machine shows its own 6-digit number and asks
  for the other's, typed by its person; `--no-verify` on both machines skips it
  (whoever uses the code first is then served), and without a terminal the
  command refuses to start unless `--no-verify` is given. The pairing deadline
  is 300 seconds with the number and 120 without.
- **pair:** `pair` creates a code and `pair code:WORDS` joins it. The
  confirmation numbers are always exchanged: each person types the number the
  other machine shows; pairing starts no service and asks no access question. `--name` and `--as` choose local and announced names.
- **peers:** `peers` lists paired machines (name, short machine key, pairing
  date), `peers rename` and `peers rm` manage the book. Settings are local; a
  removal applies to the next connection of every peer-authenticated server
  without a restart, but neither ends an open session nor voids a chat code.
- **id:** `id protect` encrypts the machine key with a passphrase typed twice
  (Argon2id and XChaCha20-Poly1305, parameters and header authenticated in the
  file, identity file version 2); run again, it changes the passphrase, and `id
  unprotect` removes it. Any command that loads a protected key asks `Passphrase
  for the machine key:` once, on the controlling terminal (`/dev/tty`, so
  standard input may be a pipe) with echo off, before it announces readiness or
  opens a listener, and fails with a clear message without a controlling
  terminal; there is no passphrase in arguments, environment variables, files or
  standard input, and a protected key stops unattended servers. A fatal signal
  at the prompt restores the terminal.
  `id rotate` keeps the protection, `id` shows whether the key is protected, and
  version 1 files keep loading. Passphrases, derived keys, the machine key
  bytes, the code password and pairing keys are zeroized after use, except the
  `spake2` 0.4 state, a known limit. Only `id protect`, `id unprotect` and `id
  rotate` keep the passphrase, for the length of the command.
- **id:** `id` shows this machine's name, short key and paired machines;
  `id rename` sets the announced name, `id rotate --address` renews this
  machine's address after a peer is lost and `id rotate` replaces a leaked identity.
- **chat:** `chat serve` opens a two-person chat with a code and for paired
  machines; the other side joins with `chat connect code:` or `chat connect
  peer:NAME`. The first admitted participant takes the session, and the banner
  says how it was admitted. `--peers-only` opens no code and needs no relay;
  `--allow NAME` admits only those machines and implies `--peers-only`. Messages survive connection losses
  of up to 60 seconds. `/send` and `/receive` exchange files that the receiver
  accepts explicitly, alongside `/status`, `/cancel`, `/reject` and `/quit`.
- **chat:** an interactive line editor keeps incoming messages above the line
  being typed, with history, Tab completion of commands and paths, and
  `--timestamps auto|always|never`.
- **chat:** status lines stand apart from the conversation with a mark: `·` for
  information, `!` for a refusal, failure or mistake, `✓` for a completed
  outcome. The editor colors marks and sender names; the standard `NO_COLOR`
  environment variable turns every color off, the prompt included. A paired
  machine is named as in the peer book (`laptop> …`, `laptop offers photos`); a
  chat opened by code shows `peer`. A mistyped command suggests the closest one,
  and a command missing its path shows its usage.
- **pipe:** `pipe serve` and `pipe connect peer:NAME[/SLOT]` connect
  stdin/stdout between two paired machines, closing each direction independently.
  `pipe serve` requires `--allow NAME` or `--allow all`, like the tunnels.
- **tunnel:** `tunnel tcp serve --to HOST:PORT` exposes a TCP service on a slot
  and `tunnel tcp connect peer:NAME[/SLOT]` opens it on a local port. Servers
  accept paired machines only, must name them with `--allow NAME` (repeatable)
  or `--allow all` (every paired machine, read at each connection), refuse to
  start without `--allow` or without any paired machine, and print the
  machines served and the command for the client. One slot
  can carry up to 64 named services (`--to SERVICE=HOST:PORT`): the client opens
  the whole group on the ports the server announces, one service with
  `peer:NAME/SLOT/SERVICE`, or moves a service with `--bind SERVICE=HOST:PORT`;
  servers accept 64 concurrent connections by default (`--max-connections`).
- **tunnel:** `tunnel http serve PATH --allow NAME|all` serves a folder to the
  browsers of paired machines and `tunnel http connect peer:NAME[/SLOT]` prints the local URL to
  open, with no web server and no TCP port on the serving machine. The folder is
  read-only (`GET`/`HEAD`, single ranges), confined to its root, with dotfiles
  hidden unless `--hidden`; it shows a listing, and HTML, SVG and XML open
  without scripts (`Content-Security-Policy: sandbox`). `--site` serves a static
  site instead: `index.html`, `404.html` and scripts. Default slot: `http`.
  A request naming a domain in `Host` gets `421 Misdirected Request`, so a page
  rebound to `127.0.0.1` (DNS rebinding) cannot read the folder.
- **slots:** `--slot [NAME]` names what a server offers (default: the command,
  such as `tunnel`, `pipe`, `inbox`, `send` or `chat`). A slot keeps a stable
  address across restarts, derived from the machine identity, and the client
  proves its machine key on every connection. Refusals say what the handshake
  proved: not paired, not listed by `--allow`, or an invalid client proof.
  A server warns when another machine takes its address at the relay or
  replaces its DNS record, and notes when the slot is back. A server on its
  default slot prints `Serving to: NAME` and a client command without `/SLOT`.
- **direct:** once paired, `--port` fixes the UDP port of a server, `--direct-only`
  runs a slot without any relay and `--addr HOST:PORT` gives the client the
  address the server printed.
- **diagnostics:** `relay check` verifies relay registration, `ping` measures
  round trips and shows whether the path is direct or relayed, and `bench`
  measures throughput in both directions. They connect with a ticket or
  `peer:NAME[/SLOT]` (the server needs `--slot` or `--peers-only`). Servers are
  open by default; `ping serve` and `bench serve` accept `--peers-only` (implies
  a slot, serves any paired machine) and `--allow NAME` (implies `--peers-only`).
- **security:** both sides of a code pair from relay-only endpoints (no UDP
  socket). A third party that derives the rendezvous ID from words 1-3 and
  connects learns none of the creator's IP addresses, and someone who squats the
  rendezvous ID learns none of the joiner's: only its temporary endpoint ID and
  home relay. n0's DNS record already held the relay URL only. The joiner
  announces the endpoint it transfers from inside the authenticated channel (the
  `payload` frame, covered by both `done` MACs) and the sender or chat creator
  serves only that endpoint. The transfer endpoints keep direct paths, reached
  only after authentication.
- **security:** the configuration directory is private (0700), lock files 0600,
  and the identity file must belong to you and be unreadable by others, with a
  `chmod 600` hint; on filesystems without POSIX modes a warning is printed and
  only the owner is checked. Remote text is escaped before reaching the
  terminal. Slot handshakes resist floods (address validation under load, no
  eviction after `hello`, deadline `max(2 s, 4 × RTT)` capped at 5 s, retries
  within `--timeout`), and a refusal before the server proof is one generic
  `unknown slot or protocol`.
- **network:** iroh's public relays are used by default. `--relay URL` selects
  your own relay, with an access token sent only to that relay; `--relay-only`
  and `--direct-only` force a single path.
- **cli:** a machine joining with a code says after 5 seconds that it is still
  waiting for the code's creator, and how long it will wait. `--help` lists
  global options under their own heading, and file errors name the path.
- **cli:** servers print the complete command to run on the other machine;
  `-v`/`-vv` show more connection detail and `--version` the build commit,
  platform and iroh versions. `ticket inspect` decodes ping and bench tickets offline, and
  settings can come from a TOML file or environment variables.
- **install:** `curl -fsSL …/install.sh | sh` (Linux) or
  `irm …/install.ps1 | iex` (Windows) installs or updates the latest release over
  HTTPS after checking its SHA-256. Archives for Linux x86_64 and Windows x86_64
  include an offline quick start and build provenance.

### Known limitations

- No prebuilt macOS archive: build from source. CI does not test macOS yet.
- Pairing and codes need a relay (public by default, or your own) once. Without a
  relay, tunnels and pipes between paired machines need `--direct-only --port`
  on the server and `--addr` on the client. There is no local network discovery.
- `ping` and `bench` servers are open by default: anyone holding the ticket or
  the slot address is served, a removed peer included, and `peers rm` does not
  stop them. Only `--peers-only` / `--allow` restrict them to paired machines, or
  `id rotate --address` cuts a former peer. They only measure the connection.
  Relay tokens control relay access, not access to your services.
- `pair` needs an interactive terminal on both machines.
- Connections already open survive `peers rm`; restart the server to cut them.
- A chat code admits whoever uses it first, even a machine removed with
  `peers rm`, while it is valid. Use `chat serve --allow NAME`, which creates
  no code, or stop the server to void its code.
- One `chat serve` runs per slot and machine; a second one needs `--slot`.
- Peer books written by development builds with per-slot access are refused:
  delete `peers.toml` and pair again.
- A former or lost peer knows the addresses of your slots and can disrupt them
  until you run `id rotate --address`; the server warns when that happens. After
  the rotation every peer must pair again, and nobody is notified.
- The identity file in the configuration directory is a secret: whoever copies it
  acts as this machine. After a leak, run `id rotate`, remove the machine with
  `peers rm` on each paired machine and pair again.
- A paired machine learns this machine's public key and can tell that several
  slots belong to the same machine until `id rotate --address`.
- The `spake2` crate has no independent audit.
- Codes passed as `code:WORDS` are visible in the process list and may stay in
  shell history; the `Code:` prompt avoids both. On Windows the prompt keeps the
  echo on, so the code stays visible on screen.
- File transfers need temporary disk space and a destination filesystem with hard
  links (not FAT/exFAT). Empty directories, permissions and timestamps are not
  preserved, and a folder is not published atomically as a whole. Chat receptions
  do not resume. There is no delivery to offline machines: an inbox or a share
  must be running.
- Standalone sendme and dumbpipe binaries cannot exchange data with this tool.
