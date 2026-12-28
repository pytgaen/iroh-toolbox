## [0.4.0] — YYYY-MM-DD

The Tab key now completes commands and the names of your paired machines.

### Features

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

- Add `clap_complete` 4.6.12, pinned to an exact version because its completion
  engine is still marked unstable.
