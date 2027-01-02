"""Drive interactive clients against a loopback-only, gated Responses fixture."""

import argparse
import csv
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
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
import threading
import time

from compare import LM, READY, Terminal, profile

MODEL = "gpt-5.4"
APPS = ("lm", "opencode", "pi", "pi-bolt", "codex", "claude")
PORT = "http://127.0.0.1:1"


def isolate(apps):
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
    for app in apps:
        source = LM if app == "lm" else shutil.which(app)
        if not source:
            raise FileNotFoundError(app)
        binary = Path(source).resolve()
        if app == "opencode" and binary.parent.name == ".bin":
            binary = (binary.parent.parent / "@opencode/cli/bin/opencode.exe").resolve()
        dst = "/target/release/lm" if app == "lm" else f"/clients/{app}"
        args += ["--ro-bind", str(binary), dst]
    for name in ("compare.py", "stream.py"):
        args += ["--ro-bind", str(Path(__file__).resolve().with_name(name)), "/bench/" + name]
    return subprocess.call([*args, "/usr/bin/python3", "-B", "/bench/stream.py", *sys.argv[1:], "--inside"])


def client(app, root, port):
    cmd, env = profile(app, root)
    base = f"http://127.0.0.1:{port}"
    url = base + "/v1"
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


def script(i):
    if not i:
        return "", "Terminal", " study"
    # Distinct letters across fragments help diff-based renderers write each
    # marker in one span even where the previous frame already had text.
    def marker(offset):
        return "".join(chr(65 + ((i-1)*2 + offset + j*3) % 26) for j in range(8))
    return (f"Review example {i:03d}", f"{marker(0)} checked. The input is valid.\n\n",
            f"{marker(1)} confirmed. The review is complete.")


def events(i, gate):
    _, first, tail = script(i)
    reply = dict(id=f"resp_{i}", model=MODEL, status="in_progress", output=[])
    item = dict(id=f"msg_{i}", role="assistant", type="message", content=[], status="in_progress")
    part = dict(type="output_text", text="", annotations=[])
    ref = dict(output_index=0, item_id=item["id"], content_index=0)
    yield "response.created", dict(response=reply)
    yield "response.output_item.added", dict(output_index=0, item=item)
    yield "response.content_part.added", dict(part=part, **ref)
    yield "response.output_text.delta", dict(delta=first, **ref)
    if not gate.wait(6):
        raise TimeoutError("first fragment did not reach the TUI")
    yield "response.output_text.delta", dict(delta=tail, **ref)
    part["text"] = first + tail
    yield "response.output_text.done", dict(text=part["text"], **ref)
    yield "response.content_part.done", dict(part=part, **ref)
    item.update(content=[part], status="completed")
    yield "response.output_item.done", dict(output_index=0, item=item)
    reply.update(output=[item], status="completed", usage=dict(
        input_tokens=100, output_tokens=20, total_tokens=120,
        input_tokens_details=dict(cached_tokens=0), output_tokens_details=dict(reasoning_tokens=0)))
    yield "response.completed", dict(response=reply)


def messages(stream):
    """Map the very same event stream onto Claude Code's Messages transport."""
    for kind, data in stream:
        if kind == "response.output_item.added":
            msg = dict(id=data["item"]["id"], type="message", model=MODEL, role="assistant",
                       content=[], stop_reason=None, stop_sequence=None, usage=dict(input_tokens=100, output_tokens=1))
            yield "message_start", dict(message=msg)
            yield "content_block_start", dict(index=0, content_block=dict(type="text", text=""))
        elif kind == "response.output_text.delta":
            yield "content_block_delta", dict(index=0, delta=dict(type="text_delta", text=data["delta"]))
        elif kind == "response.completed":
            yield "content_block_stop", dict(index=0)
            yield "message_delta", dict(delta=dict(stop_reason="end_turn", stop_sequence=None),
                                        usage=dict(output_tokens=20))
            yield "message_stop", {}


def check_history(history, turn):
    # Ignore per-agent system context. Require each exact user text block
    # and the entire preceding two-part reply with the correct role, in order.
    expected = []
    for i in range(1, turn + 1):
        prompt, first, tail = script(i)
        expected.append(("user", prompt))
        if i < turn:
            expected.append(("assistant", first + tail))
    actual = []
    for message in history:
        role = message.get("role")
        if role not in ("user", "assistant"):
            continue
        content = message.get("content", [])
        blocks = [content] if isinstance(content, str) else [block.get("text", "") for block in content]
        for text in blocks:
            if text.startswith("Review example ") or re.match(r"^[A-Z]{8} checked", text):
                actual.append((role, text))
    if actual != expected:
        raise ValueError(f"unexpected chat history for turn {turn}: {len(actual)} matched blocks")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        arrived = time.perf_counter()
        s = self.server
        try:
            raw = self.rfile.read(int(self.headers["Content-Length"]))
            body = json.loads(raw)
            path = self.path.split("?")[0]
            if s.debug:
                print(path, body.get("model"), len(raw), len(body.get("tools", [])), file=sys.stderr)
            expected = "/v1/messages" if s.app == "claude" else "/v1/responses"
            if path != expected or body.get("model") != MODEL or body.get("stream") is not True:
                raise ValueError(f"unexpected generation {path} {body.get('model')}")
            i = len(s.calls) + 1
            history = body.get("input", body.get("messages"))
            aux = (s.app == "codex" and not body.get("tools") and "title" in str(history).lower()
                   and "User prompt:" in str(history))
            if not aux:
                check_history(history, i)
            gate = threading.Event()
            if aux:
                gate.set()
                i = 0
                s.titles += 1
            else:
                s.calls.append((gate, len(raw), len(body.get("tools", [])), arrived))
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            stream = events(i, gate)
            if path == "/v1/messages":
                stream = messages(stream)
            for n, (kind, fields) in enumerate(stream):
                if path == "/v1/responses":
                    fields["sequence_number"] = n
                payload = json.dumps(dict(type=kind, **fields))
                self.wfile.write(f"event: {kind}\ndata: {payload}\n\n".encode())
                self.wfile.flush()
            if not aux:
                s.completed += 1
        except Exception as exc:
            s.errors.append(str(exc))
            self.send_error(400)


def wait(term, marker, seconds=6):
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
        if marker.encode() in data:
            return time.perf_counter()
    visible = re.sub(rb"\033\[[0-?]*[ -/]*[@-~]", b"", data).decode(errors="replace")
    raise TimeoutError(f"missing {marker!r}, output: {' '.join(visible.split())[-440:]}")


def run(app, turns, debug):
    with tempfile.TemporaryDirectory(dir=Path.home()) as root, ThreadingHTTPServer(("127.0.0.1", 0), Handler) as s:
        s.titles = 0
        s.app, s.debug, s.calls, s.errors, s.completed = app, debug, [], [], 0
        cmd, env, ready = client(app, root, s.server_port)
        term = Terminal(cmd, env)
        thread = threading.Thread(target=s.serve_forever, args=(.02,))
        thread.start()
        rows = []
        try:
            wait(term, ready)
            term.read(timeout=.4)
            for i in range(1, turns+1):
                prompt, first, tail = script(i)
                os.write(term.fd, b"\033[200~" + prompt.encode() + b"\033[201~")
                wait(term, prompt[-3:])
                term.read(timeout=.08)
                titles = s.titles
                start = time.perf_counter()
                os.write(term.fd, b"\r")
                shown = wait(term, first.split()[0])
                gate, size, tools, arrived = s.calls[i-1]
                gate.set()
                end = wait(term, tail.split()[0])
                term.read(timeout=.35)
                if s.completed != i or len(s.calls) != i or s.errors:
                    raise ValueError("did not complete exactly one generation")
                rows.append([i, (shown-start)*1000, (end-start)*1000, term.memory(), size, tools,
                             (arrived-start)*1000, s.titles-titles])
            return rows
        except Exception:
            print(app, s.errors, file=sys.stderr)
            raise
        finally:
            for gate, *_ in s.calls:
                gate.set()
            term.close()
            s.shutdown()
            thread.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--debug", action="store_true")
    parser.add_argument("--turns", type=int, default=3)
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("apps", nargs="*", default=list(APPS))
    args = parser.parse_args()
    if not 1 <= args.turns <= 999 or args.rounds < 1:
        parser.error("expected 1-999 turns and at least one round")
    if not set(args.apps) <= set(APPS):
        parser.error("unknown app")
    if not args.inside:
        sys.exit(isolate(args.apps))
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        sys.exit("expected isolated loopback")
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(["round", "app", "turn", "first_ms", "tail_ms", "rss_mib", "request_bytes", "tools",
                  "request_ms", "title_calls"])
    for n in range(args.rounds):
        offset = n % len(args.apps)
        for name in args.apps[offset:] + args.apps[:offset]:
            print(n, name, file=sys.stderr, flush=True)
            for row in run(name, args.turns, args.debug):
                out.writerow([n, name, *row])
            sys.stdout.flush()
