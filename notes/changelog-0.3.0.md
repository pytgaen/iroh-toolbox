## [0.3.0] — YYYY-MM-DD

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
