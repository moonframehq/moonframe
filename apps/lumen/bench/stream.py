"""Drive interactive clients against a loopback-only Responses fixture."""

import argparse
import csv
from contextlib import contextmanager
from importlib.util import find_spec
import json
import os
from pathlib import Path
import re
import select
import shutil
import socket
import subprocess
import sys
import tempfile
import time

from compare import LM, READY, Terminal, profile

MODEL = "gpt-5.4"
DEFAULT_APPS = ("lm", "opencode", "pi", "pi-bolt", "codex", "claude")
APPS = (*DEFAULT_APPS, "copilot", "lumen")
PORT = "http://127.0.0.1:1"
MOCK = LM.with_name("lm-mock")


def isolate(apps, driver="stream.py"):
    # The sandbox can reach only its own loopback. Mount individual binaries,
    # system libraries and the drivers, never a developer home or credentials.
    args = ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent",
            "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin",
            "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
            "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp",
            "--dir", "/home/test", "--chdir", "/home/test", "--clearenv",
            "--setenv", "HOME", "/home/test", "--setenv", "PATH", "/clients:/usr/bin",
            "--setenv", "LANG", "C.UTF-8"]
    for name in ("passwd", "group", "hosts", "nsswitch.conf", "ld.so.cache", "localtime"):
        path = Path("/etc", name)
        if path.is_file():
            args += ["--ro-bind", str(path), str(path)]
    args += ["--ro-bind", str(MOCK), "/target/release/lm-mock"]
    for app in apps:
        source = LM if app in ("lm", "lumen") else shutil.which(app)
        if not source:
            raise FileNotFoundError(app)
        binary = Path(source).resolve()
        if app == "opencode" and binary.parent.name == ".bin":
            binary = (binary.parent.parent / "@opencode/cli/bin/opencode.exe").resolve()
        dst = "/target/release/lm" if app == "lm" else f"/clients/{app}"
        args += ["--ro-bind", str(binary), dst]
    if driver == "stream.py" and "copilot" in apps:
        for name in ("pyte", "wcwidth"):
            spec = find_spec(name)
            if not spec:
                raise RuntimeError("Copilot terminal checks need pyte and wcwidth on PYTHONPATH")
            args += ["--ro-bind", str(Path(spec.origin).parent), "/bench/" + name]
    for name in dict.fromkeys(("compare.py", "stream.py", driver)):
        args += ["--ro-bind", str(Path(__file__).resolve().with_name(name)), "/bench/" + name]
    return subprocess.call([*args, "/usr/bin/python3", "-B", "/bench/" + driver, *sys.argv[1:], "--inside"])


def copilot_env(url):
    return dict(COPILOT_OFFLINE="true", COPILOT_MODEL=MODEL, COPILOT_PROVIDER_TYPE="openai",
                COPILOT_PROVIDER_BASE_URL=url, COPILOT_PROVIDER_WIRE_API="responses",
                COPILOT_PROVIDER_TRANSPORT="http")


def client(app, root, port):
    cmd, env = profile(app, root)
    base = f"http://127.0.0.1:{port}"
    url = base + "/v1"
    if app == "lumen":
        env.update(OPENAI_BASE_URL=url, OPENAI_MODEL=MODEL)
        return [*cmd, "--chat", "--workspace", "."], env, "Ask L"
    if app == "copilot":
        folder = Path(root, ".copilot")
        folder.mkdir()
        (folder / "config.json").write_text(json.dumps({"trustedFolders": [str(root)]}))
        env.update(copilot_env(url))
        return [*cmd, "--name", "Terminal study"], env, MODEL
    marker = READY[app]
    if app in ("pi", "pi-bolt"):
        agent = Path(root, ".pi/agent")
        agent.mkdir(parents=True)
        provider = dict(baseUrl=url, api="openai-responses", apiKey="offline", models=[dict(id=MODEL)])
        (agent / "models.json").write_text(json.dumps({"providers": {"fixture": provider}}))
        cmd += ["--provider", "fixture", "--model", MODEL]
        env["PI_OFFLINE"] = "1"
        marker = MODEL
    elif app == "opencode":
        config = dict(model=f"openai/{MODEL}", enabled_providers=["openai"], autoupdate=False,
                      provider=dict(openai=dict(options=dict(baseURL=url, apiKey="offline"))),
                      agent=dict(title=dict(disable=True), summary=dict(disable=True)))
        env.update(OPENCODE_CONFIG_CONTENT=json.dumps(config), OPENCODE_DISABLE_DEFAULT_PLUGINS="1")
    elif app == "codex":
        cmd = [part.replace(PORT + "/v1", url) for part in cmd]
    elif app == "claude":
        cmd += ["--name", "Terminal study", "--prompt-suggestions", "false"]
        env.update(ANTHROPIC_BASE_URL=base, ANTHROPIC_MODEL=MODEL, ANTHROPIC_AUTH_TOKEN="offline")
    elif app == "lm":
        cmd += ["--fixture-port", str(port)]
        marker = "Local fixture"
    return cmd, env, marker


def read_report(server):
    if not select.select([server.stdout], [], [], 8)[0]:
        raise TimeoutError("mock server did not report results")
    line = server.stdout.readline()
    if not line:
        raise RuntimeError("mock server terminated before reporting results")
    return json.loads(line)


@contextmanager
def mock_server(app, turns, *options):
    with subprocess.Popen([MOCK, app, str(turns), *options], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as server:
        try:
            yield server, read_report(server)
            server.stdin.write(b"Q")
            server.stdin.flush()
            if server.wait(timeout=2):
                raise RuntimeError("mock server failed")
        finally:
            if server.poll() is None:
                server.kill()


@contextmanager
def provider(app, turns, pace=None):
    options = ["--gated"] if pace is None else delivery(pace)
    with mock_server(app, turns, *options) as (server, hello):
        yield server, hello["port"], hello["script"]


def delivery(pace):
    return ["--paced-ms", str(pace), "--control"] if pace else ["--burst", "--control"]


def wait(term, *markers, seconds=6, display=None):
    # A status bar repaint can split a Copilot word over several PTY
    # writes. Keep the timestamp of the read completing the marker.
    seen = []
    data = bytearray()
    deadline = time.perf_counter() + seconds
    while (left := deadline - time.perf_counter()) > 0 and select.select([term.fd], [], [], left)[0]:
        try:
            chunk = os.read(term.fd, 65536)
        except OSError:
            break
        if not chunk:
            break
        data.extend(chunk)
        if b"\033[6n" in chunk:
            os.write(term.fd, b"\033[1;1R")
        if b"\033[c" in chunk:
            os.write(term.fd, b"\033[?1;2c")
        now = time.monotonic_ns()
        if display:
            screen, decoder = display
            screen.dirty.clear()
            decoder.feed(chunk)
        while markers:
            marker = markers[len(seen)]
            if marker.encode() not in data and not (
                display and len(marker) == 8 and marker.isupper()
                and any(marker in line for y, line in enumerate(screen.display) if y in screen.dirty)
            ):
                break
            seen.append(now)
            if len(seen) == len(markers):
                return seen
    if not markers:
        return seen
    visible = re.sub(rb"\033\[[0-?]*[ -/]*[@-~]", b"", data).decode(errors="replace")
    raise TimeoutError(f"missing {markers[len(seen)]!r}, output: {' '.join(visible.split())[-440:]}")


def run(app, turns, debug, pace):
    with tempfile.TemporaryDirectory(dir=Path.home()) as root, provider(app, turns, pace) as (server, port, script):
        cmd, env, ready = client(app, root, port)
        display = None
        if app == "copilot":
            import pyte
            class CopilotScreen(pyte.Screen):
                # The PTY driver handles queries, including private variants.
                def report_device_status(self, *args, **kwargs):
                    pass

                def report_device_attributes(self, *args, **kwargs):
                    pass

            screen = CopilotScreen(92, 30)
            display = screen, pyte.ByteStream(screen)
        term = Terminal(cmd, env)
        rows = []
        titles = 0
        try:
            wait(term, ready, display=display)
            wait(term, display=display, seconds=.4)
            for i, (prompt, first, tail) in enumerate(script, 1):
                os.write(term.fd, b"\033[200~" + prompt.encode() + b"\033[201~")
                wait(term, prompt[-3:], display=display)
                wait(term, display=display, seconds=.08)
                start = time.monotonic_ns()
                os.write(term.fd, b"\r")
                if pace is None:
                    shown, = wait(term, first, display=display)
                    server.stdin.write(b"R")
                    server.stdin.flush()
                    end, = wait(term, tail, display=display)
                else:
                    shown, end = wait(term, first, tail, seconds=6 + .012 * pace, display=display)
                wait(term, display=display, seconds=.35)
                server.stdin.write(b"S")
                server.stdin.flush()
                stats = read_report(server)
                if debug:
                    print(stats, file=sys.stderr)
                if stats["turn"] != i or not start < stats["arrived"] < shown <= end:
                    raise ValueError("missing, extra or out-of-order generation")
                rows.append([i, (shown-start)/1e6, (end-start)/1e6, term.memory(),
                             stats["bytes"], stats["tools"], (stats["arrived"]-start)/1e6,
                             stats["titles"]-titles, stats["first_ns"]/1000, stats["tail_ns"]/1000])
                titles = stats["titles"]
            if len(rows) != turns:
                raise ValueError("incomplete script")
            return rows
        finally:
            term.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--debug", action="store_true")
    parser.add_argument("--pace-ms", type=int, help="delay per word, 0 for burst, omit for gated")
    parser.add_argument("--turns", type=int, default=3)
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("apps", nargs="*", default=list(DEFAULT_APPS))
    args = parser.parse_args()
    if not 1 <= args.turns <= 999 or args.rounds < 1:
        parser.error("expected 1-999 turns and at least one round")
    if args.pace_ms is not None and not 0 <= args.pace_ms <= 1000:
        parser.error("expected 0–1000 ms per word")
    if not set(args.apps) <= set(APPS):
        parser.error("unknown app")
    if not args.inside:
        sys.exit(isolate(args.apps))
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        sys.exit("expected isolated loopback")
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(["round", "app", "turn", "first_ms", "tail_ms", "rss_mib", "request_bytes", "tools",
                  "request_ms", "title_calls", "server_first_us", "server_tail_us", "delivery"])
    for n in range(args.rounds):
        offset = n % len(args.apps)
        for name in args.apps[offset:] + args.apps[:offset]:
            print(n, name, file=sys.stderr, flush=True)
            for row in run(name, args.turns, args.debug, args.pace_ms):
                out.writerow([n, name, *row, "gated" if args.pace_ms is None else f"{args.pace_ms}ms"])
            sys.stdout.flush()
