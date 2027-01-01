"""Unix PTY check: Tab in an interactive Bash completes paired machines, options and quoted paths."""
import os
import pty
import re
import select
import sys
import tempfile
import time
from pathlib import Path

binary, home = sys.argv[1:]
# Typed keys, then the arguments the command must receive.
CASES = [
    ("set\tc\tb\t", ["setup", "completion", "bash"]),
    ("ping connect peer:n\t", ["ping", "connect", "peer:nas"]),
    # The common start, then the rest.
    ("chat connect p\tn\t", ["chat", "connect", "peer:nas"]),
    ("ping serve --allow=n\t", ["ping", "serve", "--allow=nas"]),
    ("ping serve --allow laptop,n\t", ["ping", "serve", "--allow", "laptop,nas"]),
    # A completed word is followed by a space, a folder is not.
    ("sen\tnot\tpeer:l\t", ["send", "notes.txt", "peer:laptop"]),
    ("send my\\ d\tin\t", ["send", "my dir/inner file"]),
    ("send \"my f\t", ["send", "my file"]),
    ("send odd\t", ["send", "odd $x&y"]),
    ("send ~/Doc\t", ["send", "{user}/Documents/"]),
    ("tunnel http serve not\t", ["tunnel", "http", "serve", "not"]),
]


def read(fd, quiet, until=None):
    """Reads until `until`, or until nothing came for `quiet` seconds."""
    seen = b""
    deadline = time.monotonic() + 15
    last = time.monotonic()
    while time.monotonic() < deadline:
        if select.select([fd], [], [], 0.02)[0]:
            seen += os.read(fd, 4096)
            last = time.monotonic()
            if until and until in seen:
                return seen
        elif not until and time.monotonic() - last > quiet:
            return seen
    raise AssertionError(f"the shell did not answer: {seen!r}")


with tempfile.TemporaryDirectory() as directory:
    user, files = Path(directory, "user"), Path(directory, "files")
    (user / "Documents").mkdir(parents=True)
    (files / "my dir").mkdir(parents=True)
    for name in ("my dir/inner file", "my file", "notes.txt", "odd $x&y"):
        (files / name).write_text("")
    env = {k: v for k, v in os.environ.items() if not k.startswith("IROH_")}
    env.update(IROH_TOOLBOX_HOME=home, HOME=str(user), INPUTRC="/dev/null", TERM="dumb")
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(files)
        os.execvpe("bash", ["bash", "--norc", "--noprofile", "-i"], env)
    try:
        # The function shows the arguments Bash passes. eval also suits Bash 3.2.
        setup = (
            f"PS1='$ '; eval \"$('{binary}' setup completion bash)\"; "
            "iroh-toolbox() { printf '<%s>' \"$@\"; echo END; }; echo REA''DY\n"
        )
        os.write(fd, setup.encode())
        read(fd, 0, b"READY")
        for typed, arguments in CASES:
            read(fd, 0.1)
            os.write(fd, b"iroh-toolbox ")
            for keys in re.split("(\t)", typed):
                os.write(fd, keys.encode())
                read(fd, 0.3 if keys == "\t" else 0.05)
            os.write(fd, b"\r")
            shown = read(fd, 0, b">END").decode()
            expected = "".join(f"<{a}>" for a in arguments).replace("{user}", str(user))
            assert f"{expected}END" in shown.splitlines(), f"{typed!r}: {shown!r}"
    finally:
        os.kill(pid, 9)
        os.waitpid(pid, 0)
        os.close(fd)
print("Bash completion: machines, lists, options, folders and quoted paths passed on a PTY")
