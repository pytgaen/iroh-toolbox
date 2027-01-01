"""Package a native binary, offline instructions and provenance with SHA-256."""

import argparse
import hashlib
import io
import json
import re
import subprocess
import tarfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Notices of the code and fonts that the desktop app embeds, relative to the
# Rune checkout pinned in gui/Cargo.toml.
RUNE_NOTICES = (
    "LICENSE",
    "THIRD_PARTY_NOTICES.md",
    "crates/rune-a11y/THIRD_PARTY_NOTICES.md",
    "crates/rune-svg/LICENSE-BSD-3-CLAUSE",
    "crates/rune-text-fonts/assets/Inter-LICENSE.txt",
)


def third_party_notices(target):
    """The verbatim notices of the Rune revision that the archived executable was built from."""
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--manifest-path", str(ROOT / "gui" / "Cargo.toml"), "--locked",
         "--format-version", "1", "--filter-platform", target], text=True, encoding="utf-8"))
    rune = next(package for package in metadata["packages"] if package["name"] == "rune-text-fonts")
    checkout = Path(rune["manifest_path"]).parents[2]
    parts = ["Third-party software and fonts included in iroh-toolbox-gui.\n"
             f"Source: {rune['source']}\n"]
    for name in RUNE_NOTICES:
        # A Rune update that moves a notice must fail here, not drop it.
        parts.append(f"{'=' * 78}\n{name}\n{'=' * 78}\n\n" + (checkout / name).read_text(encoding="utf-8").strip() + "\n")
    return "\n".join(parts).encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gui", action="store_true",
                        help="Package the experimental iroh-toolbox-gui desktop executable")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--target")
    parser.add_argument("--label")
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    root_version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    if args.gui:
        version = tomllib.loads((ROOT / "gui" / "Cargo.toml").read_text())["package"]["version"]
        if version != root_version:
            parser.error(f"gui/Cargo.toml version {version} differs from Cargo.toml {root_version}")
    else:
        version = root_version
    rust = subprocess.check_output(["rustc", "-vV"], text=True)
    target = args.target or next(line.removeprefix("host: ") for line in rust.splitlines() if line.startswith("host: "))
    label = args.label or f"v{version}-dev"
    if not re.fullmatch(r"[A-Za-z0-9_.-]+", target) or not re.fullmatch(r"v[0-9][A-Za-z0-9_.-]*", label):
        parser.error("target and label must be plain filename components")
    program = "iroh-toolbox-gui" if args.gui else "iroh-toolbox"
    executable = f"{program}.exe" if "windows" in target else program
    default_binary = (
        ROOT / "gui" / "target" / "release" / executable
        if args.gui else ROOT / "target" / "release" / executable
    )
    binary = (args.binary or default_binary).resolve(strict=True)
    actual = subprocess.check_output([str(binary), "--version"], text=True).strip()
    if subprocess.check_output([str(binary), "-V"], text=True).strip() != f"{program} v{version}":
        parser.error(f"binary version differs from Cargo.toml: {actual}")
    if f"  Platform  {target}" not in actual.splitlines():
        parser.error("binary platform differs from the archive target")
    if args.gui and "experimental" not in actual.lower():
        parser.error("GUI --version output must report its experimental status")
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    short_commit = subprocess.check_output(["git", "rev-parse", "--short=7", "HEAD"], cwd=ROOT, text=True).strip()
    if f"  Commit    {short_commit}" not in actual.splitlines():
        parser.error("binary commit differs from the source checkout; rebuild before packaging")
    dirty = bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT))
    if dirty and "-dev" not in label:
        parser.error("stable archives require a clean checkout; use a -dev label for local builds")
    guide_name = "QUICKSTART-GUI.txt" if args.gui else "QUICKSTART.txt"
    binary_bytes = binary.read_bytes()
    build_metadata = {
        "version": version, "label": label, "target": target,
        "commit": commit,
        "dirty": dirty,
        "rustc": rust.splitlines()[0],
        "features": [],
        "version_output": actual,
        "binary_sha256": hashlib.sha256(binary_bytes).hexdigest(),
    }
    if args.gui:
        build_metadata["package"] = program
        build_metadata["experimental"] = True
    files = {
        executable: binary_bytes,
        "LICENSE.txt": (ROOT / "LICENSE.txt").read_bytes(),
        "NOTICE.txt": (ROOT / "NOTICE").read_bytes(),
        guide_name: (ROOT / "docs" / "distribution" / guide_name).read_bytes(),
        "BUILD.json": (json.dumps(build_metadata, indent=2) + "\n").encode(),
    }
    if args.gui:
        files["THIRD-PARTY.txt"] = third_party_notices(target)
    args.output.mkdir(parents=True, exist_ok=True)
    suffix = "zip" if "windows" in target else "tar.gz"
    archive = args.output / f"{program}-{label}-{target}.{suffix}"
    if suffix == "zip":
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as output:
            for name, content in files.items():
                output.writestr(name, content)
    else:
        with tarfile.open(archive, "w:gz") as output:
            for name, content in files.items():
                entry = tarfile.TarInfo(name)
                entry.mode = 0o755 if name == executable else 0o644
                entry.size = len(content)
                output.addfile(entry, io.BytesIO(content))
    checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_name(archive.name + ".sha256").write_text(
        f"{checksum}  {archive.name}\n", encoding="utf-8", newline="\n"
    )
    print(archive)


if __name__ == "__main__":
    main()
