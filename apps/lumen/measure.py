"""Linux PTY smoke benchmark. Measures terminal output, not display latency."""

import os
from pathlib import Path
import pty
import select
import statistics
import subprocess
import termios
import time
import tempfile


BINARY = Path(__file__).parent / "target/release/lm"


def read_until(fd, marker):
    data = bytearray()
    deadline = time.monotonic() + 2
    while marker not in data:
        if time.monotonic() >= deadline or not select.select([fd], [], [], 2)[0]:
            raise TimeoutError(marker)
        chunk = os.read(fd, 65536)
        if not chunk:
            raise EOFError(marker)
        data.extend(chunk)


def trial(idle, root, *, layout=None):
    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, (30, 92))
        env = dict(os.environ, TERM="xterm-256color", XDG_CONFIG_HOME=root)
        env.pop("NO_COLOR", None)
        start = time.perf_counter_ns()
        proc = subprocess.Popen([BINARY], stdin=slave, stdout=slave, stderr=slave, env=env)
        try:
            # Layout preferences load off-thread. Wait for the requested
            # layout before sending input, even if Bare drew first.
            if layout:
                read_until(master, b"Workspace" if layout == "Studio" else b"lumen")
            else:
                read_until(master, b"Membership")
            startup = time.perf_counter_ns() - start
            start = time.perf_counter_ns()
            if layout:
                os.write(master, b"\x10")  # Ctrl P
                read_until(master, b"/model")
            else:
                os.write(master, b"\x0b")  # Ctrl K
                read_until(master, b"Choose a model")
            picker = time.perf_counter_ns() - start
            if idle:
                while select.select([master], [], [], 0.05)[0]:
                    os.read(master, 65536)
                if select.select([master], [], [], 1)[0]:
                    raise RuntimeError("unexpected terminal output while idle")
                os.write(master, b"\x1b[D" * 100)  # Left does nothing in these pickers.
                if select.select([master], [], [], 0.1)[0]:
                    raise RuntimeError("ignored keys redrew the picker")
                query = b"skills" if layout else b"work"
                os.write(master, b"\x1b[200~" + query + b"\x1b[201~")
                read_until(master, query)
            status = Path(f"/proc/{proc.pid}/status").read_text()
            rss = int(status.split("VmRSS:")[1].split()[0])
            os.write(master, b"\x03")
            if proc.wait(timeout=2) != 0:
                raise RuntimeError("unclean terminal exit")
            return startup / 1e6, picker / 1e6, rss
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
    finally:
        os.close(master)
        os.close(slave)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as root:
        trial(True, root)
        results = [trial(False, root) for _ in range(30)]
    print(f"Binary {BINARY.stat().st_size / 1024:.1f} KiB, 0 bytes in one idle second")
    print("100 ignored Left keys emitted 0 bytes, bracketed paste reached the picker")
    for metric, values in zip(("Launch ms", "Ctrl K ms", "RSS KiB"), zip(*results)):
        print(f"{metric} median {statistics.median(values):.3f}")

    for layout in ("Dusk", "Studio"):
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root) / "lumen-tui-preview"
            folder.mkdir()
            (folder / "layout").write_text(layout)
            trial(True, root, layout=layout)
            times = [trial(False, root, layout=layout)[1] for _ in range(30)]
            print(f"{layout} Ctrl P to first command median {statistics.median(times):.3f} ms")
