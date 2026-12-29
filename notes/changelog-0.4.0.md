## [0.4.0] — YYYY-MM-DD

The Tab key now completes commands and the names of your paired machines.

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
