"""Linux PTY benchmark. Requires psutil and installed CLIs. Never submits a prompt."""

import argparse
import csv
import json
import math
import os
from pathlib import Path
import pty
import select
import shutil
import signal
import statistics
import sys
import tempfile
import termios
import time

import psutil


LM = Path(__file__).resolve().parents[1] / "target/release/lm"
READY = {
    # keep-sorted start
    "claude": "❯",
    "codex": "gpt-5.4",
    "lm": "Membership",
    "opencode": "Ask anything",
    "pi": "(auto)",
    "pi-bolt": "(auto)",
    # keep-sorted end
}
KEYS = "αβγδεζηθικλμνξοπ"


def profile(app, root):
    command = [str(LM) if app == "lm" else shutil.which(app)]
    if not command[0]:
        raise FileNotFoundError(app)
    env = dict(PATH=os.environ["PATH"], HOME=root, TERM="xterm-256color",
               COLORTERM="truecolor", LANG="C.UTF-8", HTTPS_PROXY="http://127.0.0.1:1",
               HTTP_PROXY="http://127.0.0.1:1", NO_PROXY="localhost,127.0.0.1",
               OPENCODE_DISABLE_AUTOUPDATE="1", OPENCODE_DISABLE_MODELS_FETCH="1",
               PI_SKIP_VERSION_CHECK="1", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
               DISABLE_AUTOUPDATER="1")
    if app in ("pi", "pi-bolt"):
        command += ["--approve"]  # Empty disposable workspace only.
    if app == "opencode":
        command += ["--standalone"]
    if app == "codex":
        command += ["--config", 'model_provider="mock"', "--config",
                    'model_providers.mock={name="Mock",base_url="http://127.0.0.1:1/v1",wire_api="responses"}',
                    "-m", "gpt-5.4"]
        Path(root, ".codex").mkdir()
        Path(root, ".codex/config.toml").write_text(
            f'[projects.{json.dumps(root)}]\ntrust_level = "trusted"\n')
    if app == "claude":
        env.update(ANTHROPIC_BASE_URL="http://127.0.0.1:1", ANTHROPIC_AUTH_TOKEN="dummy")
        Path(root, ".claude.json").write_text(json.dumps({
            "hasCompletedOnboarding": True, "theme": "dark",
            "projects": {root: {"hasTrustDialogAccepted": True}},
        }))
    return command, env


class Terminal:
    def __init__(self, command, env):
        self.start = time.perf_counter()
        self.pid, self.fd = pty.fork()
        if not self.pid:
            try:
                os.chdir(env["HOME"])
                termios.tcsetwinsize(1, (30, 92))
                os.execve(command[0], command, env)
            finally:
                os._exit(127)

    def close(self):
        try:
            os.killpg(self.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        os.waitpid(self.pid, 0)
        os.close(self.fd)

    def read(self, marker=None, timeout=8):
        deadline = time.perf_counter() + timeout
        data = bytearray()
        while (left := deadline - time.perf_counter()) > 0:
            if not select.select([self.fd], [], [], left)[0]:
                break
            chunk = os.read(self.fd, 65536)
            if not chunk:
                raise EOFError("terminal closed")
            data.extend(chunk)
            if b"\x1b[6n" in chunk:
                os.write(self.fd, b"\x1b[1;1R")
            if b"\x1b[c" in chunk:
                os.write(self.fd, b"\x1b[?1;2c")
            if marker and marker in data:
                return time.perf_counter()
        if marker:
            raise TimeoutError(marker)
        return len(data)

    def type_key(self, char):
        if termios.tcgetattr(self.fd)[3] & termios.ECHO:
            raise RuntimeError("TTY echo enabled")
        encoded = char.encode()
        start = time.perf_counter()
        os.write(self.fd, encoded)
        return (self.read(encoded) - start) * 1000

    def memory(self):
        root = psutil.Process(self.pid)
        total = 0
        for child in [root, *root.children(recursive=True)]:
            try:
                total += child.memory_info().rss
            except psutil.NoSuchProcess:
                continue
        return total / 2**20


def trial(app):
    with tempfile.TemporaryDirectory(dir=Path.home()) as root:
        term = Terminal(*profile(app, root))
        try:
            term.read(READY[app].encode())
            term.type_key("Ω")
            launch = (time.perf_counter() - term.start) * 1000
            term.read(timeout=0.5)
            timings = []
            for char in KEYS:
                term.read(timeout=0.05)
                timings.append(term.type_key(char))
            idle = term.read(timeout=0.5)
            return [launch, term.memory(), idle, *timings]
        finally:
            term.close()


def summary(rows):
    for name in sorted({row[1] for row in rows}):
        subset = [row for row in rows if row[1] == name]
        latency = sorted(x for row in subset for x in row[5:])
        p95 = latency[math.ceil(len(latency) * .95) - 1]
        print(name, "launch ms, RSS MiB, idle bytes/500ms, key ms median/p95",
              *(round(statistics.median(r[i] for r in subset), 3) for i in (2, 3, 4)),
              round(statistics.median(latency), 3), round(p95, 3), file=sys.stderr)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("apps", nargs="*", default=list(READY))
    args = parser.parse_args()
    if not set(args.apps) <= set(READY):
        parser.error("unknown app")
    rows = []
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "app", "launch_ms", "rss_mib", "idle_bytes",
                     *(f"key_{i}_ms" for i in range(len(KEYS)))])
    for n in range(args.rounds):
        start = n % len(args.apps)
        for name in args.apps[start:] + args.apps[:start]:
            print(n, name, file=sys.stderr, flush=True)
            row = [n, name, *trial(name)]
            writer.writerow(row)
            sys.stdout.flush()
            rows.append(row)
    summary(rows)
