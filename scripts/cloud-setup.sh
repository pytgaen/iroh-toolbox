#!/usr/bin/env bash
# SessionStart hook: install the mise toolchain in Claude Code cloud sessions.
# Always exits 0 so a failed setup never breaks the session.
set -u

[ "${CLAUDE_CODE_REMOTE:-}" = "true" ] || exit 0

MISE_VERSION="v2026.12.2"
MISE_SHA256="dac16fb5eb713f043378f016d1c0b62119e19023e6a469e56504f0f10cb1bab5"
# Zig and cargo-zigbuild only serve `mise run release-local`; ziglang.org is
# not reachable from cloud sessions.
SKIP_TOOLS="zig,github:rust-cross/cargo-zigbuild"

log() { echo "cloud-setup: $*" >&2; }

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." 2>/dev/null && pwd) || {
  log "cannot resolve the repository root"
  exit 0
}

bin_dir="$HOME/.local/bin"
shims_dir="${MISE_DATA_DIR:-$HOME/.local/share/mise}/shims"
export PATH="$bin_dir:$shims_dir:$PATH"
export MISE_YES=1
export MISE_DISABLE_TOOLS="$SKIP_TOOLS"

install_mise() {
  local url tmp got
  url="https://github.com/jdx/mise/releases/download/$MISE_VERSION/mise-$MISE_VERSION-linux-x64"
  mkdir -p "$bin_dir" || return 1
  tmp=$(mktemp "$bin_dir/mise.XXXXXX") || return 1
  if ! curl -fsSL --retry 3 -o "$tmp" "$url"; then
    rm -f "$tmp"
    log "mise download failed"
    return 1
  fi
  got=$(sha256sum "$tmp" | cut -d' ' -f1)
  if [ "$got" != "$MISE_SHA256" ]; then
    rm -f "$tmp"
    log "mise checksum mismatch (got $got), refusing to install"
    return 1
  fi
  chmod 755 "$tmp" && mv "$tmp" "$bin_dir/mise"
}

setup() {
  if ! command -v mise >/dev/null 2>&1; then
    log "installing mise $MISE_VERSION"
    install_mise || return 1
  fi
  cd "$root" || return 1
  mise trust "$root/mise.toml" || log "mise trust failed"
  # Prebuilt binaries for the cargo: tools instead of source builds.
  mise use -g cargo-binstall || log "cargo-binstall unavailable, building from source"
  log "installing tools from mise.toml"
  mise install || log "mise install reported errors"
  mise reshim || true

  if [ -n "${CLAUDE_ENV_FILE:-}" ]; then
    {
      echo "export PATH=\"$bin_dir:$shims_dir:\$PATH\""
      echo "export MISE_YES=1"
      echo "export MISE_DISABLE_TOOLS=\"$SKIP_TOOLS\""
    } >>"$CLAUDE_ENV_FILE"
  fi
  log "done"
}

setup || log "setup failed, continuing without the toolchain"
exit 0
