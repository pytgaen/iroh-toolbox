"""Chat line editor on real Unix pseudo-terminals: bursts of keys, messages
above a partial line, multi-line paste and shortcuts with preserved indentation,
Tab completion, Ctrl+C and terminal restoration."""
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import subprocess
import sys
import tempfile
import termios
import time


class Client:
    def __init__(self, args, cwd):
        self.master, self.slave = pty.openpty()
        env = {k: v for k, v in os.environ.items() if not k.startswith("IROH_")}
        env["TERM"] = "xterm"

        def controlling():
            os.setsid()
            fcntl.ioctl(self.slave, termios.TIOCSCTTY, 0)

        self.process = subprocess.Popen(args, stdin=self.slave, stdout=self.slave,
                                        stderr=self.slave, env=env, cwd=cwd,
                                        preexec_fn=controlling)
        self.log = bytearray()

    def pump(self, seconds):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            if select.select([self.master], [], [], 0.02)[0]:
                try:
                    data = os.read(self.master, 4096)
                except OSError:
                    return
                self.log.extend(data)
                # Answer cursor position and Kitty/DA1 queries as a terminal emulator does.
                for _ in range(data.count(b"\x1b[6n")):
                    os.write(self.master, b"\x1b[1;1R")
                for _ in range(data.count(b"\x1b[?u\x1b[c")):
                    os.write(self.master, b"\x1b[?0u\x1b[?1;2c")

    def text(self):
        return re.sub(rb"\x1b\[[0-9;?<=>]*[A-Za-z]|\x1b[78]|\r", b"", self.log).decode(errors="replace")

    def await_text(self, text):
        until = time.monotonic() + 15
        while text not in self.text():
            assert time.monotonic() < until, self.text()[-2000:]
            self.pump(0.05)

    def type(self, keys):
        # One write: the keys reach the editor together, as over SSH or from an IME.
        os.write(self.master, keys.encode())
        self.pump(0.3)

    def finish(self, status):
        assert self.process.wait(timeout=15) == status, self.text()[-2000:]
        lflag = termios.tcgetattr(self.slave)[3]
        assert lflag & termios.ICANON and lflag & termios.ECHO, "terminal left in raw mode"

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()
        os.close(self.master)
        os.close(self.slave)


def main():
    binary, relay = sys.argv[1:]
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "holiday photos").mkdir()
        (root / "holiday photos" / "picture").write_bytes(b"picture bytes")
        (root / "inbox").mkdir()
        clients = []
        try:
            # --no-hints prints the code alone on the terminal.
            a = Client([binary, "--relay", relay, "--no-hints", "chat", "serve", "--no-progress", "--no-verify"], root)
            clients.append(a)
            until = time.monotonic() + 15
            while not (found := re.search(r"^([a-z]+(?:-[a-z]+){5})$", a.text(), re.M)):
                assert time.monotonic() < until, a.text()[-2000:]
                a.pump(0.05)
            b = Client([binary, "--relay", relay, "chat", "connect", "code:" + found[1], "--no-progress", "--no-verify"], root)
            clients.append(b)
            for client in clients:
                client.await_text("Chat ready;")
            a.type("hel")
            b.type("salut A\r")
            a.await_text("peer> salut A")
            a.type("lo B\r")
            b.await_text("peer> hello B")
            # Bracketed paste keeps all lines and indentation as one message, including a leading //.
            assert b"\x1b[?2004h" in a.log, "bracketed paste not enabled"
            assert b"\x1b[>1u" in a.log, "kitty keyboard flags not pushed"
            a.type("\x1b[200~    fn main() {\n        // comment\n\tprintln!(\"ok\");\n    }\n\x1b[201~\r")
            b.await_text("peer>     fn main() {\n          │         // comment\n          │     println!(\"ok\");\n          │     }")
            # A command pasted with its line break runs here and never reaches the peer.
            a.type("\x1b[200~/status\n\x1b[201~\r")
            a.await_text("Unacknowledged messages:")
            # Shift+Enter (Kitty CSI u), Alt+Enter and Ctrl+J each insert a newline.
            b.type("first\x1b[13;2u  second\x1b\r    third\n  fourth\r")
            a.await_text("peer> first\n          │   second\n          │     third\n          │   fourth")
            # Tab completes the command, then a directory name containing a space.
            a.type("/se\t")
            a.type("hol\t")
            a.type("\r")
            b.await_text("Peer offers holiday photos — 13 B, 1 file.")
            assert "peer> /status" not in b.text(), "a pasted command was sent as a message"
            b.type("/receive --f\t")
            b.type("in\t")
            b.type("\r")
            b.await_text("BLAKE3 verified")
            a.await_text("Peer confirms:")
            assert (root / "inbox" / "holiday photos" / "picture").read_bytes() == b"picture bytes"
            # Ctrl+C leaves; the peer, waiting for a key, ends and restores its terminal.
            a.type("\x03")
            a.finish(130)
            b.await_text("Peer left the chat.")
            b.finish(0)
            for client in clients:
                assert b"\x1b[?2004l" in client.log, "bracketed paste not disabled on exit"
                assert b"\x1b[<1u" in client.log, "kitty keyboard flags not popped on exit"
        finally:
            for client in clients:
                client.close()
    print("Chat line editor: key bursts, multi-line paste/keys, Tab completion, Ctrl+C and terminal restoration passed on PTYs")


if __name__ == "__main__":
    main()
