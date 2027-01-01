"""Fail when the desktop app resolves a command-line dependency to another version.

`gui/Cargo.lock` is separate from `Cargo.lock`, so an update of one can leave the
other archive with an older release of the same dependency.
"""

import sys
import tomllib
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def versions(lock):
    found = defaultdict(set)
    for package in tomllib.loads(lock.read_text(encoding="utf-8"))["package"]:
        found[package["name"]].add(package["version"])
    return found


def differences(root):
    cli, gui = versions(root / "Cargo.lock"), versions(root / "gui" / "Cargo.lock")
    return [f"{name}: Cargo.lock {', '.join(sorted(cli[name]))}; gui/Cargo.lock {', '.join(sorted(gui[name])) or 'none'}"
            for name in sorted(cli) if not cli[name] <= gui[name]]


if __name__ == "__main__":
    if found := differences(ROOT):
        sys.exit("The two lock files resolve shared dependencies differently:\n  " + "\n  ".join(found)
                 + "\nAlign them with: cargo update [--manifest-path gui/Cargo.toml] -p NAME --precise VERSION")
