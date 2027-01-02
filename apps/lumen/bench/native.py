"""Persistent native CLI protocols, with no ACP process or terminal."""

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

import psutil

from stream import client, delivery, isolate, mock_server, read_report

APPS = ("copilot", "pi", "pi-bolt", "lumen")


def timeout(signum, frame):
    raise TimeoutError("agent failed to reach idle")


def send(proc, data, framed=False):
    payload = json.dumps(data).encode()
    if framed:
        payload = f"Content-Length: {len(payload)}\r\n\r\n".encode() + payload
    else:
        payload += b"\n"
    proc.stdin.write(payload)
    proc.stdin.flush()


def receive(proc, framed=False):
    if not framed:
        return json.loads(proc.stdout.readline())
    header = proc.stdout.readline()
    if not header.startswith(b"Content-Length: "):
        raise ValueError("expected JSON-RPC frame")
    length = int(header.split(b":")[1])
    if not 0 < length <= 16 << 20 or proc.stdout.readline() != b"\r\n":
        raise ValueError("bad JSON-RPC frame")
    packet = json.loads(proc.stdout.read(length))
    if "error" in packet or ("id" in packet and "method" in packet):
        raise ValueError("unexpected RPC error or client request")
    return packet


def copilot_session(proc, env):
    # The SDK's session.create needs its own provider registry even when
    # the CLI process has COPILOT_PROVIDER_* in its environment.
    model = env["COPILOT_MODEL"]
    provider = dict(name="fixture", type=env["COPILOT_PROVIDER_TYPE"],
                    baseUrl=env["COPILOT_PROVIDER_BASE_URL"], wireApi=env["COPILOT_PROVIDER_WIRE_API"],
                    transport=env["COPILOT_PROVIDER_TRANSPORT"])
    inference = dict(providers=[provider], models=[dict(provider="fixture", id=model)])
    params = dict(model="fixture/" + model, inference=inference, workingDirectory=env["HOME"],
                  streaming=True, requestPermission=True)
    send(proc, dict(jsonrpc="2.0", id=1, method="session.create", params=params), True)
    while True:
        msg = receive(proc, True)
        if msg.get("id") == 1:
            return msg["result"]["sessionId"]


@dataclass
class Read:
    """Exactly one matching start/completion pair for a file-read turn."""
    expected: str | None
    call: str | None = None
    completed: bool = False

    def start(self, call, path):
        if not self.expected or not call or self.call or path != Path(self.expected).name:
            raise ValueError("unexpected read or path")
        self.call = call

    def finish(self, call, success):
        if not self.call or call != self.call or self.completed or success is not True:
            raise ValueError("unexpected or failed tool completion")
        self.completed = True

    def verify(self):
        if self.completed != bool(self.expected):
            raise ValueError("missing file read")


def copilot_turn(proc, session, i, text, expected_path=None):
    send(proc, dict(jsonrpc="2.0", id=i+1, method="session.send",
                    params=dict(sessionId=session, prompt=text)), True)
    accepted = False
    read = Read(expected_path)
    while True:
        msg = receive(proc, True)
        if msg.get("id") == i+1:
            accepted = "messageId" in msg["result"]
        if msg.get("method") != "session.event":
            continue
        params = msg["params"]
        if params["sessionId"] != session:
            raise ValueError("wrong session")
        event = params["event"]
        kind = event["type"]
        if kind == "permission.requested":
            req = event["data"]["permissionRequest"]
            if not expected_path or req["kind"] != "read" or req["path"] != expected_path:
                raise ValueError("unexpected permission request")
            send(proc, dict(jsonrpc="2.0", id=10000+i, method="session.permissions.handlePendingPermissionRequest",
                            params=dict(sessionId=session, requestId=event["data"]["requestId"],
                                        result={"kind": "approve-once"})), True)
        elif kind == "assistant.message_delta":
            yield event["data"]["deltaContent"]
        elif kind == "session.idle":
            if not accepted or event["data"].get("aborted"):
                raise ValueError("prompt not completed")
            read.verify()
            return
        elif kind == "tool.execution_start":
            data = event["data"]
            if data.get("toolName") != "view" or data.get("toolCallId") != f"call_{i}":
                raise ValueError(kind)
            read.start(data["toolCallId"], data["arguments"]["path"])
        elif kind == "tool.execution_complete":
            read.finish(event["data"]["toolCallId"], event["data"]["success"])
        elif kind == "session.error" or kind.startswith("tool.execution"):
            raise ValueError(kind)


def pi_turn(proc, text, expected_path=None):
    read = Read(expected_path)
    send(proc, dict(type="prompt", message=text))
    accepted = False
    while True:
        event = receive(proc)
        kind = event["type"]
        if kind == "response":
            accepted = event["command"] == "prompt" and event["success"]
        elif kind == "message_update":
            delta = event["assistantMessageEvent"]
            if delta["type"] == "text_delta":
                yield delta["delta"]
        elif kind == "agent_end":
            if not accepted or event["messages"][-1].get("stopReason") != "stop":
                raise ValueError("prompt not completed")
            read.verify()
            return
        elif kind in ("tool_execution_start", "tool_execution_end"):
            if event["toolName"] != "read":
                raise ValueError(kind)
            if kind == "tool_execution_start":
                read.start(event["toolCallId"], event["args"]["path"])
            else:
                read.finish(event["toolCallId"], event["isError"] is False)


def lumen_turn(proc, text, expected_path=None):
    read = Read(expected_path)
    send(proc, dict(prompt=text))
    parts = []
    while True:
        event = receive(proc)
        if event["type"] == "tool" and event["name"] == "read_file":
            read.start(event["name"], event["path"])
            read.finish(event["name"], event["success"])
            continue
        if event["type"] == "done" and event["text"] == "".join(parts):
            read.verify()
            return
        if event["type"] != "delta":
            raise ValueError("unexpected Lumen event or mismatched final text")
        parts.append(event["text"])
        yield event["text"]


def memory(pid):
    root = psutil.Process(pid)
    total = 0
    for child in [root, *root.children(recursive=True)]:
        try:
            with Path(f"/proc/{child.pid}/smaps_rollup").open() as source:
                fields = {line.split()[0]: int(line.split()[1]) for line in source
                          if line.startswith(("Pss:", "Swap:"))}
            if fields["Swap:"]:
                raise ValueError("swapped session")
            total += fields["Pss:"]
        except (ProcessLookupError, FileNotFoundError):
            if child == root:
                raise
    return round(total / 1024, 3)


def run(app, turns, pace, read_file):
    options = ["--read-file", "--control"] if read_file else delivery(pace)
    with tempfile.TemporaryDirectory(dir=Path.home()) as root, mock_server(
        app, turns, *options
    ) as (server, hello):
        if read_file:
            for n in range(1, turns + 1):
                Path(root, f"sample-{n:03}.txt").write_text(f"LUMEN_FILE_{n:03}_VERIFIED\n")
        cmd, env, _ = client(app, root, hello["port"])
        copilot = app == "copilot"
        if copilot:
            cmd = [cmd[0], "--headless", "--stdio", "--no-auto-update"]
        elif app == "lumen":
            cmd = [cmd[0], "--headless", "--workspace", "."]
        else:
            cmd += ["--mode", "rpc"]
        samples = []
        with subprocess.Popen(cmd, cwd=root, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              start_new_session=True) as proc:
            try:
                signal.alarm(15)
                if copilot:
                    session = copilot_session(proc, env)
                elif app == "lumen":
                    if receive(proc) != {"type": "ready"}:
                        raise ValueError("Lumen failed to initialize")
                else:
                    send(proc, dict(type="get_state"))
                    while (reply := receive(proc)).get("type") != "response":
                        pass
                    if not reply["success"]:
                        raise ValueError("Pi failed to initialize")
                for i, ((text, _, _), answer) in enumerate(zip(hello["script"], hello["answers"], strict=True), 1):
                    signal.alarm(15 + pace // 80)
                    parts = []
                    first = None
                    expected = str(Path(root, f"sample-{i:03}.txt")) if read_file else None
                    start = time.monotonic_ns()
                    if copilot:
                        events = copilot_turn(proc, session, i, text, expected)
                    elif app == "lumen":
                        events = lumen_turn(proc, text, expected)
                    else:
                        events = pi_turn(proc, text, expected)
                    for delta in events:
                        if first is None and delta:
                            first = time.monotonic_ns()
                        parts.append(delta)
                    idle = time.monotonic_ns()
                    if first is None or "".join(parts) != answer:
                        raise ValueError(f"unexpected streamed answer on turn {i}")
                    server.stdin.write(b"S")
                    server.stdin.flush()
                    stats = read_report(server)
                    if stats["turn"] != i or not start < stats["arrived"] <= stats["send_ns"] <= first <= idle:
                        raise ValueError("invalid request timing or turn count")
                    if app == "lumen" and stats["tools"] != 3:
                        raise ValueError("expected Lumen's three workspace tools")
                    if stats["reads"] != int(read_file):
                        raise ValueError("unexpected file read count")
                    sample = dict(turn=i, reads=stats["reads"], request_ms=(stats["arrived"]-start)/1e6,
                                  send_ms=(stats["send_ns"]-start)/1e6,
                                  first_ms=(first-start)/1e6, idle_ms=(idle-start)/1e6,
                                  request_bytes=stats["bytes"], tools=stats["tools"],
                                  server_first_us=stats["first_ns"]/1000, server_span_us=stats["span_ns"]/1000)
                    if i in (1, 10, 50, turns):
                        time.sleep(.15)
                        sample["pss_mib"] = memory(proc.pid)
                    samples.append(sample)
                return samples
            finally:
                signal.alarm(0)
                if proc.poll() is None:
                    os.killpg(proc.pid, signal.SIGKILL)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--read-file", action="store_true")
    parser.add_argument("--turns", type=int, default=100)
    parser.add_argument("--pace-ms", type=int, default=0)
    parser.add_argument("apps", nargs="*", default=APPS)
    args = parser.parse_args()
    if not 1 <= args.turns <= 999 or args.rounds < 1 or not 0 <= args.pace_ms <= 1000:
        parser.error("expected 1–999 turns, positive rounds and 0–1000 ms pacing")
    if args.read_file and args.pace_ms:
        parser.error("the read workload requires burst mode")
    if not set(args.apps) <= set(APPS) or len(args.apps) != len(set(args.apps)):
        parser.error("unknown or repeated app")
    if not args.inside:
        sys.exit(isolate(args.apps, "native.py"))
    if socket.if_nameindex() != [(1, "lo")]:
        sys.exit("expected isolated loopback")
    signal.signal(signal.SIGALRM, timeout)
    versions = {}
    for app in args.apps:
        with Path("/clients", app).open("rb") as source:
            versions[app] = hashlib.file_digest(source, "sha256").hexdigest()[:16]
    for n in range(args.rounds):
        offset = n % len(args.apps)
        for app in args.apps[offset:] + args.apps[:offset]:
            print(n, app, file=sys.stderr)
            samples = run(app, args.turns, args.pace_ms, args.read_file)
            row = dict(round=n, app=app, pace_ms=args.pace_ms, transport="native",
                       binary_sha256_prefix=versions[app], resources=dict(swapped=False), samples=samples)
            print(json.dumps(row, separators=(",", ":")), flush=True)
