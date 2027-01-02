"""Measure retained headless process RSS across repeated context compactions."""

import argparse
import json
from pathlib import Path
import signal
import subprocess
import tempfile

import psutil

from compare import LM
from native import lumen_turn, timeout
from test_session import answer, replay


def measure(binary):
    text = "a" * 48_000
    turns = 120
    replies = [answer(text)] * turns
    with tempfile.TemporaryDirectory() as root, replay(*replies) as (url, requests):
        env = dict(HOME=root, OPENAI_BASE_URL=url, OPENAI_MODEL="gpt-5.4")
        with subprocess.Popen([binary.resolve(), "--headless"], cwd=root, env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            try:
                signal.alarm(10)
                if json.loads(proc.stdout.readline()) != {"type": "ready"}:
                    raise ValueError("missing ready event")
                client = psutil.Process(proc.pid)
                for turn in range(1, turns + 1):
                    signal.alarm(10)
                    if "".join(lumen_turn(proc, f"turn {turn}")) != text:
                        raise ValueError("reply mismatch")
                    if len(requests) != turn:
                        raise ValueError("unexpected request count")
                    if turn in (1, 25, 50, 100, turns):
                        print(binary, turn, len(requests[-1]["input"]), client.memory_info().rss // 1024)
                    # The fixture indexes replies by request count. Release the payload only.
                    requests[-1].clear()
                proc.stdin.close()
                if proc.wait(timeout=5):
                    raise RuntimeError("client failed")
            finally:
                signal.alarm(0)
                if proc.poll() is None:
                    proc.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", nargs="*", type=Path, default=[LM])
    signal.signal(signal.SIGALRM, timeout)
    print("binary turn input_messages rss_kib")
    for binary in parser.parse_args().binaries:
        measure(binary)
