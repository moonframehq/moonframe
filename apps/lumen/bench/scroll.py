"""Verify rendered rows in a 92x30 Linux PTY while timing real navigation."""

import argparse
import base64
import math
import os
from pathlib import Path
import random
import re
import select
import statistics
import tempfile
import time

from compare import Terminal, profile

# The history view reserves two rows above the transcript and one below it.
ROWS = 27
WIDTH = 80
FRAME = b"\033[?25l"
CSI = re.compile(rb"\033\[([0-?]*)([ -/]*)([@-~])")


def fixture(path, count):
    rng = random.Random(57)
    with path.open("wb") as output:
        for i in range(count):
            payload = base64.b64encode(rng.randbytes(51))
            output.write(f"{i:010d}: ".encode() + payload + b"\n")


def frame(term, initial=False):
    deadline = time.perf_counter() + 4
    data = bytearray()
    while (left := deadline - time.perf_counter()) > 0:
        if not select.select([term.fd], [], [], left)[0]:
            break
        data.extend(os.read(term.fd, 65536))
        if data.endswith(FRAME) and (not initial or b"Latest" in data):
            return time.perf_counter(), bytes(data)
    raise TimeoutError("incomplete history frame")


def apply(screen, data):
    # Interpret the actual absolute cursor moves, SGR and ASCII body writes.
    # Fail closed on unknown cursor controls or any resulting cell mismatch.
    data = data.split(FRAME)[-2]
    row = col = 0
    start = 0
    for match in CSI.finditer(data):
        content = data[start:match.start()].decode()
        if 3 <= row <= 29:
            for char in content:
                if 3 <= col < WIDTH + 3:
                    screen[row - 3][col - 3] = ord(char)
                col += 1
        params, _, op = match.groups()
        if op == b"H":
            row, col = map(int, params.split(b";"))
        elif op not in (b"m", b"h", b"l"):
            raise ValueError(match.group())
        start = match.end()


def trial(path, count, steps, root):
    command, env = profile("lm", root)
    term = Terminal([*command, "--history", str(path)], env)
    screen = [bytearray(b" " * WIDTH) for _ in range(ROWS)]
    times = []
    status = Path(f"/proc/{term.pid}/status")
    try:
        with path.open("rb") as source:
            top = count - ROWS
            actions = [(None, 0)] + [(b"\033[5~", 1 - ROWS)] * steps
            if steps * (ROWS - 1) < count - ROWS:
                actions.append((b"\033[H", -count))
            actions += [(b"\033[6~", ROWS - 1)] * steps
            if steps * (ROWS - 1) < count - ROWS:
                actions += [(b"\033[F", count)]
            for key, delta in actions:
                top = max(0, min(count - ROWS, top + delta))
                if key:
                    start = time.perf_counter()
                    os.write(term.fd, key)
                end, data = frame(term, initial=not key)
                if key is None:
                    launch = (end - term.start) * 1000
                elif abs(delta) == ROWS - 1:
                    times.append((end - start) * 1000)
                apply(screen, data)
                source.seek(top * (WIDTH + 1))
                if b"\n".join(screen) + b"\n" != source.read(ROWS * (WIDTH + 1)):
                    raise AssertionError(f"wrong visible page at line {top}")
            peak = int(status.read_text().split("VmHWM:")[1].split()[0]) / 1024
        print(f"{count} lines, {len(actions)} verified frames, tail {launch:.3f} ms, "
              f"page median {statistics.median(times):.3f} ms, "
              f"p95 {sorted(times)[math.ceil(len(times)*.95)-1]:.3f} ms, "
              f"max {max(times):.3f} ms, peak RSS {peak:.2f} MiB")
    finally:
        term.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--steps", type=int, default=300, help="pages per direction, capped by file length")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as root:
        path = Path(root) / "session.txt"
        for size in (10000, 1000000):
            fixture(path, size)
            trial(path, size, min(args.steps, math.ceil((size - ROWS)/(ROWS-1))), root)
