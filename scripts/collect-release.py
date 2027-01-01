"""Verify the downloaded release archives and write the shared SHA-256 manifest.

The command-line archives are required. The desktop app is experimental: an
archive that is missing or invalid is reported and left out of the release, and
never blocks the command line.
"""

import argparse
import hashlib
import os
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CLI_TARGETS = ("x86_64-unknown-linux-musl.tar.gz", "aarch64-apple-darwin.tar.gz", "x86_64-pc-windows-msvc.zip")
GUI_TARGETS = ("x86_64-unknown-linux-gnu.tar.gz", "aarch64-apple-darwin.tar.gz", "x86_64-pc-windows-msvc.zip")
INSTALLERS = ("install.sh", "install.ps1")


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def problem(archive):
    """Why an archive cannot be published, or None when it matches its checksum file."""
    sidecar = archive.with_name(archive.name + ".sha256")
    if not archive.is_file():
        return "missing"
    if not sidecar.is_file():
        return "checksum file missing"
    if sidecar.read_text(encoding="utf-8").split() != [sha256(archive), archive.name]:
        return "checksum mismatch"
    return None


def collect(dist, tag, gui_result):
    """Leaves only publishable archives in `dist`; returns the reasons for what was left out."""
    required = [f"iroh-toolbox-{tag}-{target}" for target in CLI_TARGETS]
    optional = [f"iroh-toolbox-gui-{tag}-{target}" for target in GUI_TARGETS]
    broken = [f"{name}: {reason}" for name in required if (reason := problem(dist / name))]
    if broken:
        raise SystemExit("error: required command-line archives: " + ", ".join(broken))
    left_out = [f"{name}: {reason}" for name in optional if (reason := problem(dist / name))]
    kept = {*required, *(name for name in optional if not problem(dist / name))}
    # The publish and attestation steps take every archive found in `dist`.
    for path in [*dist.glob("*.tar.gz"), *dist.glob("*.zip")]:
        if path.name not in kept:
            if path.name not in optional:
                left_out.append(f"{path.name}: unexpected file")
            path.unlink()
    if gui_result != "success" and not left_out:
        left_out.append(f"all GUI archives are valid, but the GUI checks ended with: {gui_result}")
    for name in INSTALLERS:
        shutil.copyfile(ROOT / "scripts" / name, dist / name)
    manifest = dist / f"iroh-toolbox-{tag}-sha256sums.txt"
    manifest.write_text("".join(f"{sha256(dist / name)}  {name}\n" for name in [*sorted(kept), *INSTALLERS]),
                        encoding="utf-8", newline="\n")
    missing = [name for name in optional if name not in kept]
    return manifest, missing, left_out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--notes", type=Path, help="Release notes that must mention missing GUI archives")
    parser.add_argument("--gui-result", default="success", help="Result of the GUI workflow in this run")
    args = parser.parse_args()
    manifest, missing, left_out = collect(args.dist, args.tag, args.gui_result)
    for reason in left_out:
        print(f"::warning title=Experimental desktop app::{reason}")
    if missing and args.notes:
        with args.notes.open("a", encoding="utf-8") as notes:
            notes.write("\n> [!WARNING]\n> The experimental desktop app is incomplete in this release. Not available:\n>\n")
            notes.writelines(f"> - `{name}`\n" for name in missing)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as output:
            output.write("## Published files\n\n```text\n" + manifest.read_text(encoding="utf-8") + "```\n")
            if left_out:
                output.write("\n> [!WARNING]\n> Experimental desktop app:\n")
                output.writelines(f"> - {reason}\n" for reason in left_out)
    print(manifest.read_text(encoding="utf-8"), end="")


if __name__ == "__main__":
    main()
