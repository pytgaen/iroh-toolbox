"""Verify and exercise packaged executables outside the development checkout."""

import argparse
import hashlib
import http.server
import json
import os
import queue
import shlex
import socket
import struct
import subprocess
import tarfile
import tempfile
import threading
import time
import urllib.request
import zipfile
import zlib
from contextlib import ExitStack
from pathlib import Path

# Oldest glibc that the published Linux desktop app runs on: the suffix of the
# zigbuild target in .github/workflows/gui.yml, and the minimum in the guides.
GUI_GLIBC_MINIMUM = "2.28"
# Size in pixels of the image that `iroh-toolbox-gui --self-test` writes: the
# default window, 720x560, at the 2x scale of headless images.
GUI_SELF_TEST_SIZE = (1440, 1120)
GUI_NOTICES = ("Copyright (c) 2026 Anomaly", "Third-Party Notices", "The Inter Project Authors",
               "SIL OPEN FONT LICENSE Version 1.1")


def required_glibc(binary):
    """The newest glibc symbol version that a 64-bit little-endian ELF cannot start without."""
    data = Path(binary).read_bytes()
    if data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("not a 64-bit little-endian ELF executable")
    table, = struct.unpack_from("<Q", data, 0x28)
    entry_size, count = struct.unpack_from("<HH", data, 0x3A)
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, table + index * entry_size) for index in range(count)]
    versions = []
    for _, kind, _, _, offset, _, link, entries, _, _ in sections:
        if kind != 0x6FFFFFFE:  # SHT_GNU_verneed
            continue
        names = sections[link][4]
        for _ in range(entries):
            _, needed, _, first, following = struct.unpack_from("<HHIII", data, offset)
            cursor = offset + first
            for _ in range(needed):
                _, flags, _, name, step = struct.unpack_from("<IHHII", data, cursor)
                version = data[names + name:data.index(b"\0", names + name)].decode()
                # The loader accepts a missing version that is only weakly referenced.
                if version.startswith("GLIBC_") and version[6].isdigit() and not flags & 2:
                    versions.append(tuple(int(part) for part in version[6:].split(".")))
                cursor += step
            offset += following
    if not versions:
        raise ValueError("no glibc version requirement found")
    return ".".join(map(str, max(versions)))


def verify_glibc(binary, label):
    """Fail when a published Linux archive needs a newer glibc than the documented minimum."""
    required = required_glibc(binary)
    if tuple(map(int, required.split("."))) <= tuple(map(int, GUI_GLIBC_MINIMUM.split("."))):
        return f"glibc {required}"
    problem = f"executable requires glibc {required}, newer than the documented minimum {GUI_GLIBC_MINIMUM}"
    if "-dev" not in label:
        raise ValueError(problem)
    print(f"note: {problem}; this local build is not for publication")
    return f"glibc {required} (local build)"


def read_png(path):
    """Decode an 8-bit RGB or RGBA PNG; returns its width, height and set of pixel values."""
    data = Path(path).read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG file")
    offset, header, compressed, ended = 8, None, b"", False
    while offset < len(data) and not ended:
        length, kind = struct.unpack_from(">I4s", data, offset)
        body = data[offset + 8:offset + 8 + length]
        if len(body) != length or struct.unpack_from(">I", data, offset + 8 + length)[0] != zlib.crc32(kind + body):
            raise ValueError("corrupt PNG chunk")
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            compressed += body
        ended = kind == b"IEND"
        offset += 12 + length
    if header is None or not ended:
        raise ValueError("truncated PNG file")
    width, height, depth, color, _, _, interlace = header
    if depth != 8 or color not in (2, 6) or interlace:
        raise ValueError(f"unsupported PNG format: depth {depth}, color type {color}, interlace {interlace}")
    channels = 3 if color == 2 else 4
    stride = width * channels
    raw = zlib.decompress(compressed)
    if len(raw) != height * (stride + 1):
        raise ValueError("PNG image data has the wrong size")
    previous, pixels = bytearray(stride), set()
    for row in range(height):
        start = row * (stride + 1)
        line = bytearray(raw[start + 1:start + 1 + stride])
        method = raw[start]
        if method > 4:
            raise ValueError("invalid PNG filter")
        for index in range(stride) if method else ():
            left = line[index - channels] if index >= channels else 0
            up = previous[index]
            if method == 1:
                predicted = left
            elif method == 2:
                predicted = up
            elif method == 3:
                predicted = (left + up) // 2
            else:
                corner = previous[index - channels] if index >= channels else 0
                estimate = left + up - corner
                predicted = min((left, up, corner), key=lambda value: abs(estimate - value))
            line[index] = (line[index] + predicted) & 255
        pixels.update(bytes(line[index:index + channels]) for index in range(0, stride, channels))
        previous = line
    return width, height, pixels


def verify_windows_pe_icon(binary):
    """Verify that a Windows PE executable embeds RT_GROUP_ICON ID 1 and valid RT_ICON frames."""
    data = Path(binary).read_bytes()
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError("not a Windows MZ/PE executable")
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    if pe_off + 24 > len(data) or data[pe_off : pe_off + 4] != b"PE\0\0":
        raise ValueError("missing PE signature")
    num_sections = struct.unpack_from("<H", data, pe_off + 6)[0]
    opt_size = struct.unpack_from("<H", data, pe_off + 20)[0]
    opt_off = pe_off + 24
    if opt_size < 2 or opt_off + opt_size > len(data):
        raise ValueError("PE optional header out of bounds")
    magic = struct.unpack_from("<H", data, opt_off)[0]
    if magic == 0x20B:  # PE32+
        num_dd_off, dd_off = opt_off + 108, opt_off + 112
    elif magic == 0x10B:  # PE32
        num_dd_off, dd_off = opt_off + 92, opt_off + 96
    else:
        raise ValueError(f"unsupported PE optional header magic: {magic:#x}")
    if dd_off + 3 * 8 > opt_off + opt_size:
        raise ValueError("PE optional header too small for resource directory")
    num_dd = struct.unpack_from("<I", data, num_dd_off)[0]
    if num_dd <= 2:
        raise ValueError("PE optional header omits resource data directory")
    rsrc_rva, rsrc_size = struct.unpack_from("<II", data, dd_off + 2 * 8)
    if rsrc_rva == 0 or rsrc_size == 0:
        raise ValueError("PE executable has no .rsrc resource directory (missing icon)")

    sections = []
    sec_off = opt_off + opt_size
    if sec_off + num_sections * 40 > len(data):
        raise ValueError("PE section table out of bounds")
    for _ in range(num_sections):
        vsize, va, rsize, ra = struct.unpack_from("<IIII", data, sec_off + 8)
        sections.append((va, max(vsize, rsize), ra, rsize))
        sec_off += 40

    def rva_to_offset(rva, length=1):
        for va, span, ra, rsize in sections:
            if va <= rva and (rva - va) + length <= rsize:
                off = ra + (rva - va)
                if off + length <= len(data):
                    return off
        raise ValueError(f"RVA {rva:#x} (len {length}) is outside mapped PE sections")

    rsrc_base = rva_to_offset(rsrc_rva, min(rsrc_size, 16))

    def read_dir(rel_off):
        if rel_off + 16 > rsrc_size:
            raise ValueError("resource directory out of .rsrc bounds")
        off = rsrc_base + rel_off
        if off + 16 > len(data):
            raise ValueError("resource directory out of file bounds")
        named, id_count = struct.unpack_from("<HH", data, off + 12)
        total = named + id_count
        if rel_off + 16 + total * 8 > rsrc_size or off + 16 + total * 8 > len(data):
            raise ValueError("resource directory entries out of bounds")
        entries = []
        cursor = off + 16
        for _ in range(total):
            entry_id, entry_val = struct.unpack_from("<II", data, cursor)
            entries.append((entry_id, entry_val))
            cursor += 8
        return entries

    root_entries = dict(read_dir(0))
    if 3 not in root_entries or 14 not in root_entries:
        raise ValueError("PE .rsrc directory must contain both RT_ICON (3) and RT_GROUP_ICON (14)")

    def collect_type(type_val):
        if not (type_val & 0x8000_0000):
            raise ValueError("expected resource subdirectory")
        result = {}
        for res_id, res_val in read_dir(type_val & 0x7FFF_FFFF):
            if not (res_val & 0x8000_0000):
                raise ValueError("expected language subdirectory")
            lang_entries = read_dir(res_val & 0x7FFF_FFFF)
            if not lang_entries:
                raise ValueError(f"empty language directory for resource {res_id}")
            _, data_entry_rel = lang_entries[0]
            if data_entry_rel & 0x8000_0000:
                raise ValueError("unexpected nested subdirectory at data leaf")
            if data_entry_rel + 16 > rsrc_size or rsrc_base + data_entry_rel + 16 > len(data):
                raise ValueError("resource data entry out of bounds")
            data_rva, size = struct.unpack_from("<II", data, rsrc_base + data_entry_rel)
            file_off = rva_to_offset(data_rva, size)
            result[res_id] = data[file_off : file_off + size]
        return result

    icons = collect_type(root_entries[3])
    groups = collect_type(root_entries[14])
    if 1 not in groups:
        raise ValueError("missing RT_GROUP_ICON resource ID 1")
    group = groups[1]
    if len(group) < 6:
        raise ValueError("RT_GROUP_ICON resource is truncated")
    reserved, res_type, count = struct.unpack_from("<HHH", group, 0)
    if reserved != 0 or res_type != 1 or count == 0 or len(group) < 6 + count * 14:
        raise ValueError("invalid RT_GROUP_ICON header")
    for idx in range(count):
        bytes_in_res, icon_id = struct.unpack_from("<IH", group, 6 + idx * 14 + 8)
        if icon_id not in icons:
            raise ValueError(f"RT_GROUP_ICON references missing RT_ICON ID {icon_id}")
        payload = icons[icon_id]
        if len(payload) != bytes_in_res:
            raise ValueError(f"RT_ICON ID {icon_id} size mismatch ({len(payload)} != {bytes_in_res})")
        if not (payload.startswith(b"\x89PNG\r\n\x1a\n") or (len(payload) >= 40 and struct.unpack_from("<I", payload, 0)[0] == 40)):
            raise ValueError(f"RT_ICON ID {icon_id} is neither a PNG nor a DIB bitmap")
    return count


def unpack(archive, destination, *, gui=False):
    checksum_file = archive.with_name(archive.name + ".sha256")
    checksum, name = checksum_file.read_text().strip().split(maxsplit=1)
    if name != archive.name or hashlib.sha256(archive.read_bytes()).hexdigest() != checksum:
        raise ValueError("archive checksum mismatch")
    program = "iroh-toolbox-gui" if gui else "iroh-toolbox"
    executable = f"{program}.exe" if archive.suffix == ".zip" else program
    guide_name = "QUICKSTART-GUI.txt" if gui else "QUICKSTART.txt"
    expected = {executable, "LICENSE.txt", "NOTICE.txt", guide_name, "BUILD.json"}
    if gui:
        expected.add("THIRD-PARTY.txt")
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as source:
            if set(source.namelist()) != expected or len(source.namelist()) != len(expected):
                raise ValueError("unexpected archive contents")
            for name in expected:
                (destination / name).write_bytes(source.read(name))
    else:
        with tarfile.open(archive) as source:
            members = source.getmembers()
            if {m.name for m in members} != expected or len(members) != len(expected) or not all(m.isfile() for m in members):
                raise ValueError("unexpected archive contents")
            for name in expected:
                (destination / name).write_bytes(source.extractfile(name).read())
    binary = destination / executable
    binary.chmod(0o755)
    build = json.loads((destination / "BUILD.json").read_text())
    if hashlib.sha256(binary.read_bytes()).hexdigest() != build["binary_sha256"]:
        raise ValueError("executable checksum mismatch")
    if archive.suffix == ".zip":
        verify_windows_pe_icon(binary)
    return binary, build


P = 2**255 - 19
D = -121665 * pow(121666, -1, P) % P
BASE_Y = 4 * pow(5, -1, P) % P


def _add(a, b):
    (x1, y1), (x2, y2) = a, b
    t = D * x1 * x2 * y1 * y2 % P
    return ((x1 * y2 + x2 * y1) * pow(1 + t, -1, P) % P,
            (y1 * y2 + x1 * x2) * pow(1 - t, -1, P) % P)


def _base_point():
    y = BASE_Y
    x = pow((y * y - 1) * pow(D * y * y + 1, -1, P) % P, (P + 3) // 8, P)
    if (x * x - (y * y - 1) * pow(D * y * y + 1, -1, P)) % P:
        x = x * pow(2, (P - 1) // 4, P) % P
    return (x if x % 2 == 0 else P - x, y)


def machine_key(seed):
    """z-base-32 Ed25519 public key of a machine seed (RFC 8032), as peers.toml stores it."""
    digest = bytearray(hashlib.sha512(seed).digest()[:32])
    digest[0] &= 248
    digest[31] = (digest[31] & 127) | 64
    scalar, point, result = int.from_bytes(digest, "little"), _base_point(), (0, 1)
    while scalar:
        if scalar & 1:
            result = _add(result, point)
        point, scalar = _add(point, point), scalar >> 1
    x, y = result
    key = (y | (x & 1) << 255).to_bytes(32, "little")
    bits = "".join(f"{byte:08b}" for byte in key).ljust(260, "0")
    alphabet = "ybndrfg8ejkmcpqxot1uwisza345h769"
    return "".join(alphabet[int(bits[i:i + 5], 2)] for i in range(0, 260, 5))


def identity(binary, home, env, name):
    """Creates a machine in `home`; returns what another machine's peer book needs."""
    env = dict(env, IROH_TOOLBOX_HOME=str(home))
    for args in (["id"], ["id", "rename", name]):
        subprocess.run([str(binary), *args], env=env, check=True, capture_output=True)
    values = {}
    for line in (home / "identity").read_text().splitlines():
        key, _, value = line.partition(" = ")
        values[key] = value.strip('"')
    return {"name": name, "machine": machine_key(bytes.fromhex(values["machine_seed"])), "salt": values["salt"]}


def pair(home, local_name, other):
    """Adds `other` to the peer book of `home`, as `pair` leaves it."""
    with open(home / "peers.toml", "a", encoding="utf-8") as book:
        book.write(f'[peers.{local_name}]\nmachine = "{other["machine"]}"\nsalt = "{other["salt"]}"\n'
                   f'announced = "{other["name"]}"\npaired = "2026-11-01T10:12:00Z"\n')
    if os.name != "nt":
        (home / "peers.toml").chmod(0o600)


def start_relay(root, env):
    """Starts the official iroh-relay named by IROH_TEST_RELAY_BINARY on a loopback port."""
    relay = os.environ.get("IROH_TEST_RELAY_BINARY")
    if not relay or not Path(relay).is_file():
        raise RuntimeError("IROH_TEST_RELAY_BINARY must point to the official iroh-relay "
                           "(mise run test:relay:install); the archive smoke check needs a local relay")
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    config = root / "relay.toml"
    config.write_text(f'http_bind_addr = "127.0.0.1:{port}"\nenable_quic_addr_discovery = false\n'
                      'enable_metrics = false\n', encoding="utf-8")
    process = subprocess.Popen([relay, "--dev", "--config-path", str(config)], env=dict(env, RUST_LOG="off"),
                               stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            socket.create_connection(("127.0.0.1", port), timeout=0.5).close()
            return process, f"http://127.0.0.1:{port}"
        except OSError:
            if process.poll() is not None:
                break
            time.sleep(0.1)
    process.kill()
    raise RuntimeError("local relay did not start")


class Peer:
    def __init__(self, binary, work, env, *args):
        self.process = subprocess.Popen([str(binary), *args], cwd=work, env=env,
                                        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                        stderr=subprocess.PIPE, text=True, encoding="utf-8")
        self.lines = [queue.Queue(), queue.Queue()]
        self.logs = [[], []]
        self.readers = []
        for index, stream in enumerate([self.process.stdout, self.process.stderr]):
            def read(index=index, stream=stream):
                for line in stream:
                    self.logs[index].append(line)
                    self.lines[index].put(line.strip())
            thread = threading.Thread(target=read, daemon=True)
            thread.start()
            self.readers.append(thread)

    def line(self, index=0):
        try:
            return self.lines[index].get(timeout=20)
        except queue.Empty:
            raise RuntimeError("no expected output: " + "".join(self.logs[1])) from None

    def wait(self, success=True):
        code = self.process.wait(timeout=30)
        for reader in self.readers:
            reader.join(timeout=2)
        if (code == 0) != success:
            raise RuntimeError("unexpected exit: " + "".join(self.logs[1]))
        return "".join(self.logs[0]), "".join(self.logs[1])

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait(timeout=5)
        for reader in self.readers:
            reader.join(timeout=2)


def smoke(archive):
    with tempfile.TemporaryDirectory(prefix="iroh-archive-") as temporary, ExitStack() as cleanup:
        root = Path(temporary)
        binary, build = unpack(archive, root)
        env = {key: value for key, value in os.environ.items()
               if not key.startswith("IROH_") and not key.lower().endswith("_proxy")}
        env["NO_PROXY"] = "*"
        # The extracted executable must work without Rust/Python or the checkout
        # on its PATH. Python remains only the parent process driving the test.
        env["PATH"] = str(root)
        actual = subprocess.check_output([str(binary), "--version"], cwd=root, env=env, text=True).strip()
        if actual != build["version_output"]:
            raise RuntimeError("packaged version mismatch")
        work_a, work_b = root / "a", root / "b"
        for work in (work_a, work_b):
            (work / "home").mkdir(parents=True)
        source = work_a / "my-folder"
        (source / "nested").mkdir(parents=True)
        (source / "nested" / "hello.txt").write_bytes(b"hello from A\n")
        (source / "zero").write_bytes(b"")
        # Two machines on one host: each has its own identity and peer book.
        relay, relay_url = start_relay(root, env)
        cleanup.callback(relay.wait, 5)
        cleanup.callback(relay.kill)
        envs = {work: dict(env, IROH_TOOLBOX_HOME=str(work / "home")) for work in (work_a, work_b)}

        def peer(work, *args):
            result = Peer(binary, work, envs[work], "--relay", relay_url, *args)
            cleanup.callback(result.close)
            return result

        def send(output="./received"):
            sender = peer(work_a, "send", "./my-folder", "--no-verify")
            code = sender.line()
            if len(code.split("-")) != 6:
                raise RuntimeError("send did not print a six-word code")
            for _ in range(20):
                suggestion = sender.line(1)
                if suggestion.startswith("iroh-toolbox "):
                    break
            else:
                raise RuntimeError("no remote command suggestion")
            # The suggestion leaves the code out of the process list: it is typed
            # at a prompt. Without a terminal, B passes it as `code:WORDS`.
            command = shlex.split(suggestion)
            if command != ["iroh-toolbox", "--relay", relay_url + "/", "receive", "code:",
                           "--no-verify", "--output", "./received"]:
                raise RuntimeError("unexpected remote command: " + suggestion)
            command[4] = f"code:{code}"
            command[-1] = output
            receiver = Peer(binary, work_b, envs[work_b], *command[1:])
            cleanup.callback(receiver.close)
            return sender, receiver

        sender, receiver = send()
        stdout, stderr = receiver.wait()
        if stdout or "BLAKE3 verified" not in stderr:
            raise RuntimeError("missing verified receiver result")
        sender.wait()
        for name in ["nested/hello.txt", "zero"]:
            if (source / name).read_bytes() != (work_b / "received/my-folder" / name).read_bytes():
                raise RuntimeError("received content mismatch")
        sender, receiver = send()
        _, stderr = receiver.wait(success=False)
        if "destination already exists" not in stderr or "BLAKE3 verified" in stderr:
            raise RuntimeError("overwrite refusal did not identify the collision")
        if (work_b / "received/my-folder/nested/hello.txt").read_bytes() != b"hello from A\n":
            raise RuntimeError("collision changed existing content")
        sender, receiver = send("./received-again")
        receiver.wait()
        sender.wait()
        if (work_b / "received-again/my-folder/nested/hello.txt").read_bytes() != b"hello from A\n":
            raise RuntimeError("retry with a new output directory failed")

        # Pair A and B the way `pair` leaves their books (it needs a terminal for the
        # confirmation number); A's tunnel server then admits B with --allow b.
        machine_a = identity(binary, work_a / "home", env, "a")
        machine_b = identity(binary, work_b / "home", env, "b")
        pair(work_a / "home", "b", machine_b)
        pair(work_b / "home", "a", machine_a)

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                data = b"hello from A\n"
                self.send_response(200)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *_args):
                pass

        service = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        cleanup.callback(service.server_close)
        thread = threading.Thread(target=service.serve_forever, daemon=True)
        thread.start()
        cleanup.callback(service.shutdown)
        server = peer(work_a, "tunnel", "tcp", "serve", "--to", f"127.0.0.1:{service.server_port}",
                      "--slot", "web", "--allow", "b")
        for _ in range(20):
            suggestion = server.line(1)
            if suggestion.startswith("iroh-toolbox "):
                break
        else:
            raise RuntimeError("no remote command suggestion")
        if shlex.split(suggestion)[-4:-2] != ["connect", "peer:a/web"]:
            raise RuntimeError("unexpected tunnel command: " + suggestion)
        client = peer(work_b, "tunnel", "tcp", "connect", "peer:a/web", "--bind", "127.0.0.1:0")
        bound = client.line(1).removeprefix("TCP listening on ")
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        for _ in range(2):
            with opener.open(f"http://{bound}/hello.txt", timeout=15) as response:
                if response.read() != b"hello from A\n":
                    raise RuntimeError("HTTP response mismatch")
        print(f"{archive.name}: SHA-256, code-paired folder, empty file, collision refusal and two HTTP requests to a paired machine passed ({build['target']})")


def smoke_gui(archive):
    with tempfile.TemporaryDirectory(prefix="iroh-gui-archive-") as temporary:
        root = Path(temporary)
        binary, build = unpack(archive, root, gui=True)
        if build.get("experimental") is not True or build.get("package") != "iroh-toolbox-gui":
            raise RuntimeError("GUI BUILD.json must record package and experimental status")
        guide = (root / "QUICKSTART-GUI.txt").read_text(encoding="utf-8").lower()
        if "experimental" not in guide or "removed" not in guide:
            raise RuntimeError("QUICKSTART-GUI.txt must state that the GUI is experimental and may be removed")
        notices = (root / "THIRD-PARTY.txt").read_text(encoding="utf-8")
        if missing := [text for text in GUI_NOTICES if text not in notices]:
            raise RuntimeError(f"THIRD-PARTY.txt lacks the notices of Rune or Inter: {missing}")
        checks = ["SHA-256", "provenance", "notices"]
        if "linux-gnu" in build["target"]:
            if f"glibc {GUI_GLIBC_MINIMUM}" not in guide:
                raise RuntimeError(f"QUICKSTART-GUI.txt must state the minimum: glibc {GUI_GLIBC_MINIMUM}")
            checks.append(verify_glibc(binary, build["label"]))
        env = {key: value for key, value in os.environ.items()
               if not key.startswith("IROH_") and not key.lower().endswith("_proxy")}
        env["NO_PROXY"] = "*"
        env["PATH"] = str(root)
        actual = subprocess.check_output([str(binary), "--version"], cwd=root, env=env, text=True).strip()
        if actual != build["version_output"]:
            raise RuntimeError("packaged GUI version mismatch")
        short = subprocess.check_output([str(binary), "-V"], cwd=root, env=env, text=True).strip()
        if short != f"iroh-toolbox-gui v{build['version']}":
            raise RuntimeError("packaged GUI short version mismatch")
        help_text = subprocess.check_output([str(binary), "--help"], cwd=root, env=env, text=True)
        if "experimental" not in help_text.lower() or "--config" not in help_text:
            raise RuntimeError("packaged GUI --help missing expected content")
        bad = subprocess.run([str(binary), "--unknown-flag"], cwd=root, env=env,
                             capture_output=True, text=True)
        if bad.returncode == 0:
            raise RuntimeError("packaged GUI accepted an unknown flag")
        # The self-test draws the main screen with built-in data: it must not
        # create or read a machine identity.
        image, home = root / "self-test.png", root / "unused-home"
        drawn = subprocess.run([str(binary), "--self-test", str(image)], cwd=root,
                               env=dict(env, IROH_TOOLBOX_HOME=str(home)), capture_output=True, text=True, timeout=120)
        if drawn.returncode != 0:
            raise RuntimeError(f"packaged GUI cannot draw its main screen (exit {drawn.returncode}): "
                               f"{drawn.stdout}{drawn.stderr}")
        if home.exists():
            raise RuntimeError("GUI self-test touched the machine identity directory")
        width, height, pixels = read_png(image)
        if (width, height) != GUI_SELF_TEST_SIZE:
            raise RuntimeError(f"GUI self-test image is {width}x{height}, expected {GUI_SELF_TEST_SIZE}")
        # Antialiased text alone gives dozens of shades; a blank window gives one.
        if len(pixels) < 16:
            raise RuntimeError(f"GUI self-test image is blank or nearly so ({len(pixels)} colors)")
        checks += ["CLI flags", f"main screen drawn ({width}x{height}, {len(pixels)} colors)"]
        if archive.suffix == ".zip":
            checks.append("embedded PE icon")
        print(f"{archive.name}: {', '.join(checks)} passed ({build['target']})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gui", action="store_true",
                        help="Verify experimental iroh-toolbox-gui archive(s)")
    parser.add_argument("archives", nargs="*", type=Path)
    args = parser.parse_args()
    if args.archives:
        archives = args.archives
    elif args.gui:
        archives = sorted(Path("dist").glob("iroh-toolbox-gui-*.tar.gz")) + sorted(Path("dist").glob("iroh-toolbox-gui-*.zip"))
    else:
        archives = sorted(Path("dist").glob("*.tar.gz")) + sorted(Path("dist").glob("*.zip"))
    if not archives:
        parser.error("no GUI archives; run mise run gui:dist first" if args.gui else "no archives; run mise run dist first")
    for archive in archives:
        resolved = archive.resolve(strict=True)
        is_gui = args.gui or resolved.name.startswith("iroh-toolbox-gui-")
        if args.gui and not resolved.name.startswith("iroh-toolbox-gui-"):
            parser.error(f"--gui archive name must start with iroh-toolbox-gui-: {resolved.name}")
        if is_gui:
            smoke_gui(resolved)
        else:
            smoke(resolved)


if __name__ == "__main__":
    main()
