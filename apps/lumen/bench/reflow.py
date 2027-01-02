"""Time a large live transcript from width change to first PTY output on Linux."""
import argparse
import os
from pathlib import Path
import statistics
import tempfile
import termios
import time

from compare import LM, Terminal, profile
from test_session import answer, fixture


LINES = {
    "unbroken": "x" * 190,
    "words": ("lorem ipsum dolor " * 11)[:190],
    "accented": ("lorém ipsum dolor " * 11)[:190],
}


def measure(binary, kind, columns):
    line = LINES[kind]
    text = (line + "\n") * 8100 + "ENDING"
    with tempfile.TemporaryDirectory() as root, fixture(answer(text)) as (server, url, requests):
        _, env = profile("lm", root)
        env.update(OPENAI_BASE_URL=url, OPENAI_MODEL="gpt-5.4")
        term = Terminal([str(binary.resolve()), "--chat"], env)
        try:
            term.read(b"Ask L")
            termios.tcsetwinsize(term.fd, (40, 200))
            term.read(timeout=.1)
            os.write(term.fd, b"test\r")
            server.handle_request()
            term.read(b"ENDING")
            term.read(timeout=.1)
            times = []
            for width in [columns + 1, columns] * 6:
                start = time.perf_counter()
                termios.tcsetwinsize(term.fd, (40, width))
                first = term.read(b"\x1b", timeout=2)
                times.append((first - start) * 1000)
                term.read(timeout=.03)
            if len(requests) != 1:
                raise RuntimeError("unexpected provider requests")
            print(f"{binary} {kind} at {columns}: median {statistics.median(times):.3f} ms, max {max(times):.3f} ms")
        finally:
            term.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", nargs="*", type=Path, default=[LM])
    for binary in parser.parse_args().binaries:
        for kind in LINES:
            for columns in (200, 100):
                measure(binary, kind, columns)
