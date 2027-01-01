"""Exercise the two release interfaces together on Unix, without an agent account.

    cargo build --locked -p simple-worker -p simple-worker-host
    python3 -I scripts/test_simple_worker.py

SIMPLE_WORKER_BIN_DIR can point to a different build (e.g. a release build).
"""

from contextlib import contextmanager
import json
import os
from pathlib import Path
import select
import shlex
import subprocess
import tempfile
import time
import unittest


DEFAULT_BIN = Path(__file__).resolve().parents[1] / "target" / "debug"
BIN = Path(os.environ.get("SIMPLE_WORKER_BIN_DIR", DEFAULT_BIN)).resolve()
HOST = BIN / "simple-worker-host"
WORKER = BIN / "simple-worker"
ARGS = ["", "café ☾", "$(touch unexpected)"]
REQUEST = {"program": "record", "args": ARGS, "timeoutMs": 5000}


def script(path, body):
    path.write_text("#!/bin/sh\nset -eu\n" + body)
    path.chmod(0o700)
    return str(path)


class WorkerTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.project = self.home / "worker project"
        self.project.mkdir()
        self.desktop = self.home / "host project"
        self.desktop.mkdir()
        self.env = {"HOME": str(self.home), "PATH": "/usr/bin:/bin", "HOST_ONLY": "private"}
        record = script(self.home / "record", """\
test -z "${HOST_ONLY-}" || exit 9
printf '%s\\n' "$@" >> log
printf 'recorded\\n'
printf 'diagnostic\\n' >&2
""")
        waiting = script(self.home / "waiting", """\
sleep 30 &
echo $! > child
wait
""")
        config = self.home / "worker.json"
        config.write_text(json.dumps({
            "id": "box", "root": str(self.project), "maxTimeoutMs": 10000,
            "commands": [
                {"name": "record", "program": record, "args": ARGS, "allowUnattended": True},
                {"name": "wait", "program": waiting, "args": [], "allowUnattended": True},
                {"name": "read", "program": "/bin/cat", "args": ["log"], "allowUnattended": True},
            ],
        }))
        config.chmod(0o600)
        self.local = {"program": str(WORKER), "config": str(config)}
        self.targets = self.home / ".config/simple/targets.json"
        self.targets.parent.mkdir(parents=True, mode=0o700)
        self.bind("box")

    def bind(self, target, **overrides):
        value = {"id": target, "local": {**self.local, **overrides}}
        self.targets.write_text(json.dumps({"targets": [value]}))
        self.targets.chmod(0o600)

    def run_request(self, request=REQUEST, *, target="box", code=0):
        reply = subprocess.run(
            [HOST, "run", "--target", target], cwd=self.desktop, env=self.env,
            text=True, input=json.dumps(request), capture_output=True, timeout=15,
        )
        self.assertEqual(reply.returncode, code, (reply.stdout, reply.stderr))
        if code == 0:
            return json.loads(reply.stdout)
        return reply.stderr

    def tearDown(self):
        self.assertEqual(list(self.desktop.iterdir()), [])
        self.assertFalse((self.project / "unexpected").exists())

    def test_literal_arguments_and_separate_streams(self):
        self.assertEqual(self.run_request(), {
            "exitCode": 0, "stdout": "recorded\n", "stderr": "diagnostic\n",
        })
        self.assertEqual((self.project / "log").read_text().splitlines(), ARGS)

    def test_denied_command_is_a_reply(self):
        for change in [{"program": "missing"}, {"args": ["changed"]}]:
            self.assertIn("error", self.run_request({**REQUEST, **change}))
        self.assertFalse((self.project / "log").exists())

    def test_wrong_machine_does_not_run(self):
        self.bind("other")
        self.run_request(target="other", code=2)
        self.assertFalse((self.project / "log").exists())

    def test_detached_chat_preflight(self):
        # Simple checks the binding with empty stdin before starting the agent.
        for target in ("box", "unknown"):
            with self.subTest(target=target):
                probe = subprocess.run(
                    [HOST, "mcp", "--target", target], cwd=self.desktop, env=self.env,
                    stdin=subprocess.DEVNULL, capture_output=True, timeout=5,
                )
                self.assertEqual(probe.returncode == 0, target == "box", probe.stderr)
                self.assertEqual(probe.stdout, b"")
        self.assertFalse((self.project / "log").exists())

    def test_lost_result_never_repeats_write(self):
        # Forward only the real worker's hello. Keep consuming until the worker
        # finishes so the loss happens after the side effect, never before it.
        cut = script(self.home / "cut", f"""\
{shlex.quote(str(WORKER))} "$@" | {{
    IFS= read -r hello
    printf '%s\\n' "$hello"
    cat >/dev/null
}}
""")
        self.bind("box", program=cut)
        self.assertIn("outcome unknown", self.run_request(code=3))
        self.bind("box")
        reply = self.run_request({"program": "read", "args": ["log"], "timeoutMs": 5000})
        self.assertEqual(reply["stdout"].splitlines(), ARGS)

    @contextmanager
    def mcp(self):
        with subprocess.Popen(
            [HOST, "mcp", "--target", "box"], cwd=self.desktop, env=self.env,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
        ) as server:
            def send(method, params, number=None):
                request = {"jsonrpc": "2.0", "method": method, "params": params}
                if number is not None:
                    request["id"] = number
                server.stdin.write((json.dumps(request) + "\n").encode())

            def rpc(method, params, number):
                send(method, params, number)
                self.assertTrue(select.select([server.stdout], [], [], 15)[0], method)
                response = json.loads(server.stdout.readline())
                self.assertEqual(response["id"], number)
                self.assertNotIn("error", response)
                return response["result"]

            try:
                rpc("initialize", {
                    "protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": {"name": "worker-test", "version": "1"},
                }, 1)
                send("notifications/initialized", {})
                yield send, rpc
                server.stdin.close()
                self.assertEqual(server.wait(timeout=5), 0)
            finally:
                if server.poll() is None:
                    server.kill()

    def test_chat_host_mcp(self):
        with self.mcp() as (_, rpc):
            tools = rpc("tools/list", {}, 2)["tools"]
            self.assertEqual([tool["name"] for tool in tools], ["worker_exec"])
            result = rpc("tools/call", {"name": "worker_exec", "arguments": REQUEST}, 3)
            self.assertFalse(result.get("isError"), result)
            self.assertIn("recorded", json.dumps(result["content"]))
            self.assertEqual((self.project / "log").read_text().splitlines(), ARGS)

    def test_worker_owner_can_revoke_access_during_a_chat(self):
        with self.mcp() as (_, rpc):
            call = {"name": "worker_exec", "arguments": REQUEST}
            self.assertFalse(rpc("tools/call", call, 2)["isError"])
            path = self.home / "worker.json"
            config = json.loads(path.read_text())
            config["commands"][0]["allowUnattended"] = False
            path.write_text(json.dumps(config))
            reply = rpc("tools/call", call, 3)
            self.assertTrue(reply["isError"])
            self.assertIn("unattended execution", json.dumps(reply["content"]))
            self.assertIn("unattended execution", self.run_request()["error"])
            self.assertEqual((self.project / "log").read_text().splitlines(), ARGS)

    def test_chat_cancellation_and_disconnect_stop_grandchildren(self):
        child = self.project / "child"
        for cancel in (True, False):
            with self.subTest(cancel=cancel):
                with self.mcp() as (send, rpc):
                    send("tools/call", {
                        "name": "worker_exec", "arguments": {"program": "wait", "timeoutMs": 10000},
                    }, 4)
                    deadline = time.monotonic() + 5
                    while not child.exists() or not child.stat().st_size:
                        self.assertLess(time.monotonic(), deadline, "worker never started")
                        time.sleep(0.01)
                    pid = int(child.read_text())
                    child.unlink()
                    if cancel:
                        send("notifications/cancelled", {"requestId": 4})
                        self.assertEqual(rpc("ping", {}, 5), {})
                deadline = time.monotonic() + 2
                while True:
                    try:
                        os.kill(pid, 0)
                    except ProcessLookupError:
                        break
                    self.assertLess(time.monotonic(), deadline, "grandchild survived cancellation")
                    time.sleep(0.01)


if __name__ == "__main__":
    unittest.main()
