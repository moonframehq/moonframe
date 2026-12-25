"""Real daemon + stdio clients, using disposable state only. Run after cargo build."""

import json
import os
import plistlib
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from contextlib import ExitStack, contextmanager
from datetime import datetime, timezone

BIN = Path(sys.argv[1]).resolve()
SCOPE = "simple-test"


def request_id():
    return uuid.uuid4().hex


@contextmanager
def server():
    p = subprocess.Popen([BIN, "serve", root])
    try:
        for _ in range(500):
            if p.poll() is not None:
                raise RuntimeError("scheduler exited")
            if (root / "s").exists():
                break
            time.sleep(0.02)
        else:
            raise RuntimeError("listener timeout")
        yield p
    finally:
        p.kill()
        p.wait()
        (root / "s").unlink(missing_ok=True)


def admin(op, scope=SCOPE, **args):
    output = subprocess.check_output(
        [BIN, "admin", root, scope, op, "-"],
        env=dict(os.environ, MOONFRAME_SCHEDULER_TOKEN=owner),
        input=json.dumps(args).encode(), timeout=10,
    )
    return json.loads(output)["data"]


class Client:
    def __init__(self, token):
        self.p = subprocess.Popen(
            [BIN, "mcp", root], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            env=dict(os.environ, MOONFRAME_SCHEDULER_TOKEN=token), bufsize=0,
        )
        # A wedged bridge can hold the Linux pipe lock even after select()
        # reports readable data. Killing it unblocks the reader in that case.
        self.watchdog = threading.Timer(30, self.timeout)
        self.watchdog.start()
        stack.callback(self.close)
        self.count = 0
        self.hints = []
        self.buffer = b""
        self.rpc("initialize", protocolVersion="2025-11-25", capabilities={},
                 clientInfo={"name": "smoke", "version": "1"})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def timeout(self):
        print("MCP bridge exceeded 30 seconds", file=sys.stderr)
        self.p.kill()

    def close(self):
        try:
            self.p.stdin.close()
            self.p.wait(timeout=5)
        finally:
            self.watchdog.cancel()
            if self.p.poll() is None:
                self.p.kill()
                self.p.wait()
            self.p.stdout.close()

    def send(self, message):
        self.p.stdin.write(json.dumps(message).encode() + b"\n")

    def read(self):
        while b"\n" not in self.buffer:
            assert select.select([self.p.stdout], [], [], 8)[0], "timeout"
            part = os.read(self.p.stdout.fileno(), 65536)
            assert part, "unexpected disconnect"
            self.buffer += part
        line, self.buffer = self.buffer.split(b"\n", 1)
        return json.loads(line)

    def rpc(self, method, **params):
        self.count += 1
        self.send({"jsonrpc": "2.0", "method": method, "id": self.count, "params": params})
        while True:
            reply = self.read()
            if "id" in reply:
                assert reply["id"] == self.count, reply
                return reply.get("result", reply)
            self.hints.append(reply)

    def call(self, name, **args):
        result = self.rpc("tools/call", name=name, arguments=args)
        assert not result.get("isError") and "error" not in result, result
        data = result["structuredContent"]
        assert json.loads(result["content"][0]["text"]) == data
        return data["data"]


def exercise():
    with server(), ExitStack() as clients:
        global stack
        stack = clients
        receiver = admin("grant", role="receiver")["token"]
        host = Client(receiver)
        pair = host.call("receiver_register", request_id=request_id(),
                         installation_id="test", modes=["wake_conversation"], background=False)
        r = {"receiver_id": pair["receiver_id"]}
        binding = host.call("receiver_bind", **r, request_id=request_id(), handle="session",
                            label="Review", generation=1)["binding_id"]
        agent = admin("grant", role="agent", current=binding)["token"]
        chat = Client(agent)
        for prefix in ("schedule://subscriptions/", "schedule://jobs/"):
            unknown = prefix.ljust(512, "a")
            for method in ("resources/read", "resources/subscribe", "resources/unsubscribe"):
                assert chat.rpc(method, uri=unknown)["error"]["code"] == -32002
                # The last character takes two UTF-8 bytes, bringing the URI to 513.
                assert chat.rpc(method, uri=unknown[:-1] + "é")["error"]["code"] == -32602
        assert all(not t["name"].startswith("receiver_") for t in chat.rpc("tools/list")["tools"])
        assert chat.rpc("tools/call", name="receiver_pending", arguments=r)["error"]["code"] == -32602
        admin("publish", id="ci", version=1, result={"status": "running"})
        plan = dict(request_id=request_id(), title="CI", target="current",
                    action={"id": "source.latest", "version": 1, "input": {"source": "ci"}},
                    interval_seconds=60, mode="once", expires_in="1h",
                    instruction="Explain the result.", limits={"turns": 1, "wall_seconds": 60})
        draft = chat.call("schedule_watch", **plan)
        assert chat.call("schedule_watch", **plan) == draft
        assert chat.call("schedule_list")["items"] == []
        assert draft["plan"]["delivery"]["target"] == binding
        approved = admin("approve", id=draft["review_id"])
        job = {"job_id": approved["job_id"], "if_revision": approved["revision"]}
        other = Client(admin("grant", scope="other", role="agent")["token"])
        assert other.call("schedule_list")["items"] == []
        assert other.rpc("tools/call", name="schedule_get", arguments={"job_id": job["job_id"]})["isError"]
        uri = "schedule://subscriptions/" + pair["subscription_id"] + "/events"
        host.rpc("resources/subscribe", uri=uri)
        before = host.call("schedule_events", subscription_id=pair["subscription_id"])
        run = chat.call("schedule_run_now", request_id=request_id(), **job)
        admin("approve", id=run["review_id"])
        assert host.call("receiver_pending", **r)["items"] == []
        admin("publish", id="ci", version=2, result={"status": "failed"})
        run = chat.call("schedule_run_now", request_id=request_id(), **job)
        admin("approve", id=run["review_id"])
        events = host.call("schedule_events", subscription_id=pair["subscription_id"], cursor=before["cursor"])
        assert any(e["topic"] == "action.changed" for e in events["items"])
        assert any(h["params"]["uri"] == uri for h in host.hints)
        assert chat.call("schedule_get", job_id=job["job_id"])["job"]["state"] == "disarmed"
    print("Passed isolation, review, silent baseline, live hints, changed result and disarm")
    with server(), ExitStack() as clients:
        stack = clients
        host = Client(receiver)
        pending = host.call("receiver_pending", **r)["items"]
        assert len(pending) == 1
        target = dict(**r, delivery_id=pending[0]["delivery_id"])
        lease = host.call("receiver_claim", request_id=request_id(), **target)
        other = Client(receiver)
        assert other.rpc("tools/call", name="receiver_claim",
                         arguments=dict(**target, request_id=request_id()))["isError"]
        claim = dict(**target, lease_id=lease["lease_id"])
        host.call("receiver_accept", request_id=request_id(), **claim)
        args = dict(**claim, request_id=request_id(), binding_id=binding, if_revision=1)
        dispatch = host.call("receiver_authorize", **args)
        assert host.call("receiver_authorize", **args) == dispatch
        assert admin("guards") == ["session"]
        assert dispatch["result"] == {"status": "failed"}
        ref = dict(**target, dispatch_id=dispatch["dispatch_id"])
        host.call("receiver_receipt", **ref, request_id=request_id(), state="started", turn_id="t1")
        assert host.rpc("tools/call", name="receiver_receipt",
                        arguments=dict(**ref, request_id=request_id(), state="completed", turn_id="wrong"))["isError"]
        host.call("receiver_receipt", **ref, request_id=request_id(), state="completed", turn_id="t1")
        assert host.call("receiver_status", **target)["item"]["state"] == "completed"
        assert not host.call("receiver_pending", **r)["items"]
        assert admin("guards") == []
        print("Passed restart recovery, exclusive claim, dispatch replay and matching turn")
        chat = Client(agent)
        when = datetime.fromtimestamp(time.time()+2, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        draft = chat.call("schedule_propose", request_id=request_id(), plan={
            "title": "Alarm", "action": {"id": "reminder", "version": 1, "input": {"message": "hello"}},
            "trigger": {"kind": "at", "at": when}, "delivery": {"kind": "notify", "when": "success"}})
        admin("approve", id=draft["review_id"])
        stream = chat.call("schedule_actions")["subscription_id"]
        chat.rpc("resources/subscribe", uri="schedule://subscriptions/" + stream + "/events")
        while True:
            message = chat.read()
            if message["method"] == "notifications/resources/updated":
                break
        assert admin("inbox")[0]["result"]["message"] == "hello"
        print("Passed idle timer, pushed update and durable reminder")


with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
    # Exceed sockaddr_un on both Linux and macOS, including during restart.
    root = Path(tmp) / ("profile-" * 16)
    owner = subprocess.check_output([BIN, "init", root], text=True).strip()
    plist = subprocess.check_output([BIN, "launchd", root])
    assert owner.encode() not in plist
    assert plistlib.loads(plist)["ProgramArguments"] == [str(BIN), "serve", str(root.resolve())]
    exercise()
