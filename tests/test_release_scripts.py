"""Release metadata must reject stale binaries and unfinished release notes."""

import importlib.util
import io
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zlib
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("package_release", ROOT / "scripts/package-release.py")
package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package)
spec = importlib.util.spec_from_file_location("smoke_archive", ROOT / "scripts/smoke-archive.py")
smoke_archive = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke_archive)
spec = importlib.util.spec_from_file_location("smoke_install", ROOT / "scripts/smoke-install.py")
smoke_install = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke_install)
spec = importlib.util.spec_from_file_location("collect_release", ROOT / "scripts/collect-release.py")
collect_release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(collect_release)
spec = importlib.util.spec_from_file_location("check_locks", ROOT / "scripts/check-locks.py")
check_locks = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check_locks)


class PackagingTests(unittest.TestCase):
    def package(self, *, binary_commit="abcdef0", dirty=False, label="v0.1.0",
                gui=False, gui_version=None, status_line="  Status    experimental\n",
                notices=package.RUNE_NOTICES):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text('[package]\nversion = "0.1.0"\n')
            if gui:
                (root / "gui").mkdir()
                (root / "gui/Cargo.toml").write_text(f'[package]\nversion = "{gui_version or "0.1.0"}"\n')
            (root / "LICENSE.txt").write_text("Apache-2.0")
            (root / "NOTICE").write_text("Notice")
            guide_name = "QUICKSTART-GUI.txt" if gui else "QUICKSTART.txt"
            guide = root / "docs/distribution" / guide_name
            guide.parent.mkdir(parents=True)
            guide.write_text("Offline guide (experimental, may be removed)")
            binary = root / "binary"
            binary.write_bytes(b"executable fixture")
            program = "iroh-toolbox-gui" if gui else "iroh-toolbox"
            for name in notices:
                (root / "rune" / name).parent.mkdir(parents=True, exist_ok=True)
                (root / "rune" / name).write_text(f"notice from {name}")

            def output(args, **kwargs):
                if args[0] == "rustc":
                    return "rustc test\nhost: x86_64-unknown-linux-gnu\n"
                if args[0] == "git":
                    if args[1] == "status":
                        return b" M src/main.rs\n" if dirty else b""
                    return "abcdef0" if "--short=7" in args else "abcdef0" + "1" * 33
                if args[0] == "cargo":
                    manifest = root / "rune/crates/rune-text-fonts/Cargo.toml"
                    return json.dumps({"packages": [
                        {"name": "rune-text-fonts", "manifest_path": str(manifest), "source": "git+pinned"}]})
                if args[-1] == "-V":
                    return f"{program} v0.1.0\n"
                extra = status_line if gui else ""
                return (f"{program} v0.1.0\n"
                        f"{extra}"
                        f"  Commit    {binary_commit}\n"
                        "  Platform  x86_64-unknown-linux-gnu\n")

            argv = ["package-release", "--binary", str(binary), "--label", label]
            if gui:
                argv.insert(1, "--gui")
            with patch.object(package, "ROOT", root), patch.object(sys, "argv", argv), \
                    patch.object(package.subprocess, "check_output", side_effect=output), \
                    redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                package.main()
            archive_path = next((root / "dist").glob("*.tar.gz"))
            with tarfile.open(archive_path) as archive:
                return archive_path.name, set(archive.getnames()), json.load(archive.extractfile("BUILD.json"))

    def test_rejects_binary_from_another_commit(self):
        with self.assertRaises(SystemExit) as error:
            self.package(binary_commit="deadbee")
        self.assertEqual(error.exception.code, 2)

    def test_rejects_dirty_stable_archive(self):
        with self.assertRaises(SystemExit) as error:
            self.package(dirty=True)
        self.assertEqual(error.exception.code, 2)

    def test_dev_archive_records_dirty_checkout(self):
        _, _, build = self.package(dirty=True, label="v0.1.0-dev")
        self.assertTrue(build["dirty"])
        self.assertTrue(build["commit"].startswith("abcdef0"))

    def test_clean_stable_archive_records_commit(self):
        _, _, build = self.package()
        self.assertFalse(build["dirty"])

    def test_gui_archive_packages_quickstart_and_experimental_metadata(self):
        name, members, build = self.package(gui=True)
        self.assertEqual(name, "iroh-toolbox-gui-v0.1.0-x86_64-unknown-linux-gnu.tar.gz")
        self.assertEqual(
            members,
            {"iroh-toolbox-gui", "LICENSE.txt", "NOTICE.txt", "QUICKSTART-GUI.txt", "THIRD-PARTY.txt",
             "BUILD.json"},
        )
        self.assertEqual(build["package"], "iroh-toolbox-gui")
        self.assertTrue(build["experimental"])

    def test_gui_archive_needs_every_third_party_notice(self):
        with self.assertRaises(FileNotFoundError):
            self.package(gui=True, notices=package.RUNE_NOTICES[:-1])

    def test_gui_packaging_rejects_version_drift_and_missing_experimental_status(self):
        with self.assertRaises(SystemExit) as error:
            self.package(gui=True, gui_version="0.2.0")
        self.assertEqual(error.exception.code, 2)
        with self.assertRaises(SystemExit) as error:
            self.package(gui=True, status_line="")
        self.assertEqual(error.exception.code, 2)


class ReleaseNotesTests(unittest.TestCase):
    def notes(self, heading, *, draft=False, version="0.1.0", public=True):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text('[package]\nversion = "0.1.0"\n')
            (root / "CHANGELOG.md").write_text("# Changelog\n\nNo releases have been published yet.\n")
            if public:
                (root / "CHANGELOG.md").write_text(f"# Changelog\n\n## [{version}] — {heading}\n\n- Feature.\n")
            (root / "notes").mkdir()
            (root / f"notes/changelog-{version}.md").write_text(
                f"## [{version}] — {heading}\n\n- Draft feature.\n")
            args = [sys.executable, str(ROOT / "scripts/release-notes.py"), f"v{version}"]
            if draft:
                args.append("--draft")
            return subprocess.run(args,
                                  cwd=root, capture_output=True, text=True)

    def test_requires_finished_release_notes(self):
        self.assertEqual(self.notes("Unreleased").returncode, 2)
        self.assertEqual(self.notes("2026-99-99").returncode, 2)
        self.assertEqual(self.notes("YYYY-MM-DD").returncode, 2)
        result = self.notes("2026-10-27")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "- Feature.\n")

    def test_preview_uses_draft_without_requiring_version_bump(self):
        result = self.notes("YYYY-MM-DD", draft=True, version="0.2.0", public=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "- Draft feature.\n")
        self.assertEqual(self.notes("2026-99-99", draft=True).returncode, 2)

    def test_stable_release_cannot_fall_back_to_draft(self):
        result = self.notes("2026-10-27", public=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("CHANGELOG.md", result.stderr)

    def test_stable_release_requires_matching_manifest(self):
        self.assertEqual(self.notes("2026-10-27", version="0.2.0").returncode, 2)

    def test_stable_release_requires_matching_gui_manifest(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text('[package]\nversion = "0.2.0"\n')
            (root / "gui").mkdir()
            (root / "gui/Cargo.toml").write_text('[package]\nversion = "0.1.0"\n')
            (root / "CHANGELOG.md").write_text("# Changelog\n\n## [0.2.0] — 2026-10-27\n\n- Feature.\n")
            result = subprocess.run(
                [sys.executable, str(ROOT / "scripts/release-notes.py"), "v0.2.0"],
                cwd=root, capture_output=True, text=True)
            self.assertEqual(result.returncode, 2)
            self.assertIn("gui/Cargo.toml", result.stderr)
            # Once the tag is pushed, the experimental app cannot block the command line.
            result = subprocess.run(
                [sys.executable, str(ROOT / "scripts/release-notes.py"), "v0.2.0", "--gui-optional"],
                cwd=root, capture_output=True, text=True)
            self.assertEqual((result.returncode, result.stdout), (0, "- Feature.\n"), result.stderr)
            self.assertIn("::warning", result.stderr)

    def test_draft_is_required_for_preview(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text('[package]\nversion = "0.1.0"\n')
            result = subprocess.run(
                [sys.executable, str(ROOT / "scripts/release-notes.py"), "v0.1.0", "--draft"],
                cwd=root, capture_output=True, text=True)
            self.assertEqual(result.returncode, 2)
            self.assertIn("missing notes/changelog-0.1.0.md", result.stderr)


class CollectReleaseTests(unittest.TestCase):
    TAG = "v0.2.0"
    CLI = ["iroh-toolbox-v0.2.0-" + target for target in collect_release.CLI_TARGETS]
    GUI = ["iroh-toolbox-gui-v0.2.0-" + target for target in collect_release.GUI_TARGETS]

    def collect(self, names, *, change=lambda dist: None, gui_result="success"):
        """Runs the script on fake archives; returns published names, manifest names, output and notes."""
        with tempfile.TemporaryDirectory() as temporary:
            dist, notes, summary = Path(temporary) / "dist", Path(temporary) / "notes.md", Path(temporary) / "summary.md"
            dist.mkdir()
            notes.write_text("- Feature.\n")
            for name in names:
                (dist / name).write_text(f"content of {name}")
                (dist / f"{name}.sha256").write_text(f"{collect_release.sha256(dist / name)}  {name}\n")
            change(dist)
            argv = ["collect-release", self.TAG, "--dist", str(dist), "--notes", str(notes), "--gui-result", gui_result]
            output = io.StringIO()
            with patch.object(sys, "argv", argv), redirect_stdout(output), \
                    patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(summary)}):
                collect_release.main()
            manifest = (dist / f"iroh-toolbox-{self.TAG}-sha256sums.txt").read_text().splitlines()
            for line in manifest:
                checksum, name = line.split("  ")
                self.assertEqual(checksum, collect_release.sha256(dist / name))
            published = {path.name for pattern in ("*.tar.gz", "*.zip") for path in dist.glob(pattern)}
            warned = "::warning" in output.getvalue()
            self.assertEqual(warned, "[!WARNING]" in summary.read_text())
            return published, {line.split("  ")[1] for line in manifest}, warned, notes.read_text()

    def test_complete_release_publishes_everything_without_warning(self):
        published, listed, warned, notes = self.collect(self.CLI + self.GUI)
        self.assertEqual(published, {*self.CLI, *self.GUI})
        self.assertEqual(listed, {*published, "install.sh", "install.ps1"})
        self.assertFalse(warned)
        self.assertEqual(notes, "- Feature.\n")

    def test_missing_gui_archives_do_not_block_the_command_line(self):
        published, listed, warned, notes = self.collect(self.CLI + self.GUI[:1], gui_result="failure")
        self.assertEqual(published, {*self.CLI, self.GUI[0]})
        self.assertEqual(listed, {*published, "install.sh", "install.ps1"})
        self.assertTrue(warned)
        self.assertNotIn(self.GUI[0], notes)
        self.assertTrue(all(name in notes for name in self.GUI[1:]))

    def test_invalid_gui_archive_is_never_published(self):
        def truncate(dist):
            (dist / self.GUI[0]).write_text("partial")
            (dist / f"{self.GUI[1]}.sha256").unlink()
            (dist / "iroh-toolbox-gui-v9.9.9-other.zip").write_text("unexpected")

        published, listed, warned, notes = self.collect(self.CLI + self.GUI, change=truncate)
        self.assertEqual(published, {*self.CLI, self.GUI[2]})
        self.assertEqual(listed, {*published, "install.sh", "install.ps1"})
        self.assertTrue(warned)
        self.assertTrue(all(name in notes for name in self.GUI[:2]))

    def test_failed_gui_checks_warn_even_with_valid_archives(self):
        published, _, warned, _ = self.collect(self.CLI + self.GUI, gui_result="failure")
        self.assertEqual(published, {*self.CLI, *self.GUI})
        self.assertTrue(warned)

    def test_command_line_archives_stay_required(self):
        with self.assertRaisesRegex(SystemExit, "x86_64-unknown-linux-musl.tar.gz: missing"):
            self.collect(self.CLI[1:] + self.GUI)
        with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
            self.collect(self.CLI + self.GUI, change=lambda dist: (dist / self.CLI[0]).write_text("partial"))


class LockFileTests(unittest.TestCase):
    def test_reports_a_dependency_resolved_differently(self):
        def lock(*packages):
            return "".join(f'[[package]]\nname = "{name}"\nversion = "{version}"\n' for name, version in packages)

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "gui").mkdir()
            (root / "Cargo.lock").write_text(lock(("syn", "1.0.1"), ("syn", "2.0.1")))
            (root / "gui/Cargo.lock").write_text(lock(("syn", "1.0.1"), ("syn", "2.0.1"), ("rune", "0.0.1")))
            self.assertEqual(check_locks.differences(root), [])
            (root / "gui/Cargo.lock").write_text(lock(("syn", "1.0.1"), ("syn", "2.0.2")))
            self.assertEqual(len(check_locks.differences(root)), 1)
            self.assertIn("2.0.2", check_locks.differences(root)[0])


class ArchiveSmokeTests(unittest.TestCase):
    @staticmethod
    def elf(*versions):
        """A minimal ELF64 whose verneed section requires the given (version, flags) of libc.so.6."""
        names, offsets = b"\0libc.so.6\0", []
        for version, _ in versions:
            offsets.append(len(names))
            names += version.encode() + b"\0"
        need = struct.pack("<HHIII", 1, len(versions), 1, 16, 0)
        for index, (_, flags) in enumerate(versions):
            need += struct.pack("<IHHII", 0, flags, index + 2, offsets[index], 16 if index + 1 < len(versions) else 0)
        header = bytearray(64)
        header[:6] = b"\x7fELF\x02\x01"
        struct.pack_into("<Q", header, 0x28, 64 + len(names) + len(need))
        struct.pack_into("<HH", header, 0x3A, 64, 2)
        section = struct.Struct("<IIQQQQIIQQ")
        return (bytes(header) + names + need
                + section.pack(0, 3, 0, 0, 64, len(names), 0, 0, 1, 0)
                + section.pack(0, 0x6FFFFFFE, 0, 0, 64 + len(names), len(need), 0, 1, 4, 0))

    def test_glibc_requirement_ignores_weak_versions_and_guards_published_archives(self):
        with tempfile.TemporaryDirectory() as temporary:
            binary = Path(temporary) / "app"
            binary.write_bytes(self.elf(("GLIBC_2.2.5", 0), ("GLIBC_2.17", 0), ("GLIBC_2.39", 2), ("GCC_3.0", 0)))
            self.assertEqual(smoke_archive.required_glibc(binary), "2.17")
            self.assertEqual(smoke_archive.verify_glibc(binary, "v0.2.0"), "glibc 2.17")
            binary.write_bytes(self.elf(("GLIBC_2.9", 0), ("GLIBC_2.43", 0)))
            with self.assertRaisesRegex(ValueError, "requires glibc 2.43"):
                smoke_archive.verify_glibc(binary, "v0.2.0")
            with redirect_stdout(io.StringIO()) as output:
                smoke_archive.verify_glibc(binary, "v0.2.0-dev")
            self.assertIn("not for publication", output.getvalue())

    def test_linux_gui_baseline_is_the_same_in_ci_and_guides(self):
        minimum = smoke_archive.GUI_GLIBC_MINIMUM
        workflow = (ROOT / ".github/workflows/gui.yml").read_text(encoding="utf-8")
        self.assertEqual(re.findall(r'^ +glibc: "([^"]+)"$', workflow, re.MULTILINE), [minimum])
        for guide in ("docs/distribution/QUICKSTART-GUI.txt", "docs/guides/installation.md"):
            self.assertIn(f"glibc {minimum}", (ROOT / guide).read_text(encoding="utf-8"), guide)

    @staticmethod
    def png(rows, *, filters=None):
        def chunk(kind, body):
            return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

        raw = b"".join(bytes([(filters or [0] * len(rows))[index]]) + bytes(row) for index, row in enumerate(rows))
        header = struct.pack(">IIBBBBB", len(rows[0]) // 3, len(rows), 8, 2, 0, 0, 0)
        return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))

    def test_png_reader_undoes_filters_and_rejects_damage(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "image.png"
            path.write_bytes(self.png([[9, 9, 9] * 4] * 2))
            self.assertEqual(smoke_archive.read_png(path), (4, 2, {bytes([9, 9, 9])}))
            # Sub, Up, Average and Paeth encodings of the same flat rows.
            path.write_bytes(self.png([[9, 9, 9, 0, 0, 0], [0] * 6, [5, 5, 5, 0, 0, 0], [0] * 6], filters=[1, 2, 3, 4]))
            self.assertEqual(smoke_archive.read_png(path), (2, 4, {bytes([9, 9, 9])}))
            damaged = bytearray(self.png([[1, 2, 3, 4, 5, 6]]))
            damaged[-20] ^= 1
            path.write_bytes(damaged)
            with self.assertRaises(ValueError):
                smoke_archive.read_png(path)
            path.write_bytes(self.png([[1, 2, 3]])[:-12])
            with self.assertRaisesRegex(ValueError, "truncated"):
                smoke_archive.read_png(path)

    """The archive smoke check pairs machines by writing their peer books."""

    ALPHABET = "ybndrfg8ejkmcpqxot1uwisza345h769"

    def test_machine_key_is_the_z_base_32_ed25519_public_key(self):
        # RFC 8032 section 7.1, test 1.
        seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        expected = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
        key = smoke_archive.machine_key(seed)
        self.assertEqual(len(key), 52)
        bits = "".join(f"{self.ALPHABET.index(char):05b}" for char in key)[:256]
        self.assertEqual(int(bits, 2).to_bytes(32, "big").hex(), expected)

    def test_pair_appends_a_private_peer_book_entry(self):
        with tempfile.TemporaryDirectory() as temporary:
            home = Path(temporary)
            other = {"name": "b", "machine": "m" * 52, "salt": "salt"}
            smoke_archive.pair(home, "laptop", other)
            smoke_archive.pair(home, "phone", other)
            book = (home / "peers.toml").read_text()
            self.assertIn('[peers.laptop]\nmachine = "' + "m" * 52 + '"', book)
            self.assertIn("[peers.phone]", book)
            self.assertNotIn("access", book)
            if os.name != "nt":
                self.assertEqual((home / "peers.toml").stat().st_mode & 0o777, 0o600)

    def test_relay_binary_is_required(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(os.environ, {"IROH_TEST_RELAY_BINARY": ""}):
            with self.assertRaisesRegex(RuntimeError, "IROH_TEST_RELAY_BINARY"):
                smoke_archive.start_relay(Path(temporary), {})

    def test_pe_icon_validator_rejects_non_pe_and_missing_rsrc(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "fake.exe"
            path.write_bytes(b"not a pe")
            with self.assertRaisesRegex(ValueError, "MZ/PE"):
                smoke_archive.verify_windows_pe_icon(path)

            # Minimal PE32+ header with zeroed resource data directory.
            pe = bytearray(0x200)
            pe[0:2] = b"MZ"
            pe[0x3C:0x40] = (0x80).to_bytes(4, "little")
            pe[0x80:0x84] = b"PE\0\0"
            pe[0x80 + 20 : 0x80 + 22] = (0xF0).to_bytes(2, "little")
            pe[0x80 + 24 : 0x80 + 26] = (0x20B).to_bytes(2, "little")
            pe[0x80 + 24 + 108 : 0x80 + 24 + 112] = (16).to_bytes(4, "little")
            path.write_bytes(pe)
            with self.assertRaisesRegex(ValueError, r"\.rsrc"):
                smoke_archive.verify_windows_pe_icon(path)

            # Truncated optional header must raise ValueError, not struct.error.
            path.write_bytes(pe[: 0x80 + 30])
            with self.assertRaisesRegex(ValueError, "optional header"):
                smoke_archive.verify_windows_pe_icon(path)


@unittest.skipIf(os.name == "nt", "install.sh targets Linux and macOS")
class InstallScriptTests(unittest.TestCase):
    """install.sh against a local server shaped like GitHub release downloads."""

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.home = self.root / "home"
        self.home.mkdir()
        self.release = self.root / "release"
        self.release.mkdir()
        executable = self.root / "iroh-toolbox"
        executable.write_text('#!/bin/sh\necho "iroh-toolbox v0.1.0"\n')
        self.archive = self.root / "archive.tar.gz"
        with tarfile.open(self.archive, "w:gz") as archive:
            entry = archive.gettarinfo(executable, "iroh-toolbox")
            entry.mode = 0o755
            with executable.open("rb") as content:
                archive.addfile(entry, content)
        self.published = "iroh-toolbox-v0.1.0-x86_64-unknown-linux-musl.tar.gz"
        smoke_install.publish(self.release, "v0.1.0", [
            (self.archive, self.published),
            (self.archive, "iroh-toolbox-v0.1.0-aarch64-apple-darwin.tar.gz"),
        ])

    def install(self, *args, platform=("Linux", "x86_64"), apple_silicon=False, tag="v0.1.0", path=None,
                base_url=None):
        tools = self.root / "tools"
        tools.mkdir(exist_ok=True)
        uname = tools / "uname"
        uname.write_text(f'#!/bin/sh\ncase "$1" in -s) echo {platform[0]} ;; -m) echo {platform[1]} ;; esac\n')
        uname.chmod(0o755)
        # hw.optional.arm64 is 1 on Apple silicon, Rosetta included.
        sysctl = tools / "sysctl"
        sysctl.write_text(f'#!/bin/sh\necho {int(apple_silicon)}\n')
        sysctl.chmod(0o755)
        with smoke_install.release_server(self.release, tag) as url:
            env = {"HOME": str(self.home), "PATH": f"{tools}:{path or os.environ['PATH']}",
                   "IROH_TOOLBOX_INSTALL_BASE_URL": base_url or url}
            return subprocess.run(["sh", str(ROOT / "scripts/install.sh"), *args], env=env,
                                  capture_output=True, text=True, timeout=60)

    def test_installs_the_latest_release_after_checking_its_checksum(self):
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("version    v0.1.0 (latest)", result.stdout)
        self.assertIn("checksum   verified (iroh-toolbox-v0.1.0-sha256sums.txt)", result.stdout)
        self.assertIn('export PATH="$HOME/.local/bin:$PATH"', result.stdout)
        installed = self.home / ".local/bin/iroh-toolbox"
        self.assertTrue(os.access(installed, os.X_OK))
        self.assertIn(f"  installed  {installed}\niroh-toolbox v0.1.0\n", result.stdout)

    def test_version_and_directory_options_and_replacement(self):
        bin_dir = self.root / "custom bin"
        first = self.install("--version", "0.1.0", "--bin-dir", str(bin_dir))
        self.assertEqual(first.returncode, 0, first.stderr)
        self.assertNotIn("(latest)", first.stdout)
        again = self.install("--version", "v0.1.0", "--bin-dir", str(bin_dir))
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertIn("replaced   iroh-toolbox v0.1.0", again.stdout)
        self.assertTrue((bin_dir / "iroh-toolbox").is_file())

    def test_refuses_a_tampered_archive_and_keeps_the_installation(self):
        self.assertEqual(self.install().returncode, 0)
        installed = self.home / ".local/bin/iroh-toolbox"
        before = installed.read_bytes()
        (self.release / self.published).write_bytes(self.archive.read_bytes() + b"tampered")
        result = self.install()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("checksum mismatch", result.stderr)
        self.assertEqual(installed.read_bytes(), before)

    def test_explains_missing_releases_and_platforms(self):
        cases = [
            (dict(args=["--version", "v9.9.9"]), "release v9.9.9 not found"),
            (dict(args=["--version", "latest"]), "invalid version"),
            (dict(platform=("Linux", "aarch64")), "no release archive for Linux aarch64"),
            (dict(platform=("Darwin", "x86_64")), "no release archive for macOS x86_64 (Intel)"),
            (dict(platform=("MINGW64_NT-10.0", "x86_64")), "use install.ps1"),
            (dict(tag=None), "no published release found"),
        ]
        for options, message in cases:
            with self.subTest(message):
                result = self.install(*options.pop("args", []), **options)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(message, result.stderr)
        self.assertFalse((self.home / ".local/bin/iroh-toolbox").exists())

    def test_installs_the_apple_silicon_archive_on_macos(self):
        for name, options in [("arm64", dict(platform=("Darwin", "arm64"), apple_silicon=True)),
                              ("Rosetta", dict(platform=("Darwin", "x86_64"), apple_silicon=True))]:
            with self.subTest(name):
                result = self.install(**options)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("platform   aarch64-apple-darwin", result.stdout)
                self.assertTrue(os.access(self.home / ".local/bin/iroh-toolbox", os.X_OK))

    def test_refuses_plain_http_outside_loopback(self):
        for base_url in ["http://example.com/releases", "http://localhost:1@example.com/releases",
                         "ftp://127.0.0.1/releases"]:
            with self.subTest(base_url):
                result = self.install(base_url=base_url)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("IROH_TOOLBOX_INSTALL_BASE_URL must use https", result.stderr)
                self.assertNotIn("iroh-toolbox installer", result.stdout)
        self.assertFalse((self.home / ".local/bin/iroh-toolbox").exists())

    @unittest.skipUnless(shutil.which("wget"), "wget is not installed")
    def test_wget_replaces_a_missing_curl(self):
        tools = self.root / "no-curl"
        tools.mkdir()
        for tool in ["sh", "mktemp", "rm", "awk", "cut", "sed", "tail", "tar", "gzip", "mkdir", "cp",
                     "chmod", "mv", "cat", "wget", "sha256sum", "shasum"]:
            if found := shutil.which(tool):
                (tools / tool).symlink_to(found)
        result = self.install(path=str(tools))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("version    v0.1.0 (latest)", result.stdout)
