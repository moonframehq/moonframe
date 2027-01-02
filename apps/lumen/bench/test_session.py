"""Exercise the real Responses client with a disposable home and loopback SSE."""

from contextlib import closing, contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
from threading import Thread
import unittest


def event(kind, **fields):
    payload = json.dumps(dict(type=kind, **fields), ensure_ascii=False)
    return f"event: {kind}\ndata: {payload}\n\n".encode()


def delta(text):
    return event("response.output_text.delta", delta=text, output_index=0, content_index=0)


def answer(text, *, prefix=""):
    # The final item includes every delta, including those sent before a pause.
    message = dict(type="message", role="assistant", content=[dict(type="output_text", text=prefix + text)])
    return delta(text) + event("response.completed", response=dict(status="completed", output=[message]))


def tool(name, *, sequence=1, **args):
    item = dict(id=f"fc_{sequence}", type="function_call", name=name, arguments=json.dumps(args),
                call_id=f"call_{sequence}", status="completed")
    return (event("response.output_item.done", output_index=0, item=item)
            + event("response.completed", response=dict(status="completed", output=[item])))


@contextmanager
def fixture(*batches, models=None):
    requests = []

    class Provider(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path != "/v1/models":
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            ids = ("gpt-demo-fast", "gpt-demo-review") if models is None else models
            self.wfile.write(json.dumps({"data": [{"id": model} for model in ids]}).encode())

        def do_POST(self):
            self.connection.settimeout(5)
            requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            if len(requests) > len(batches):
                self.send_error(400)
                return
            batch = batches[len(requests) - 1]
            if isinstance(batch, int):
                self.send_response(batch)
                self.send_header("Content-Type", "application/json")
                if batch == 429:
                    self.send_header("Retry-After", "1")
                self.end_headers()
                self.wfile.write(b'{"error":{"message":"private-diagnostic"}}')
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            if callable(batch):
                batch(self.wfile)
            else:
                self.wfile.write(batch)

        def log_message(self, *args):
            pass

    with HTTPServer(("127.0.0.1", 0), Provider) as server:
        server.timeout = 5
        yield server, f"http://127.0.0.1:{server.server_port}/v1", requests


@contextmanager
def replay(*batches, models=None):
    with fixture(*batches, models=models) as (server, url, requests):
        thread = Thread(target=server.serve_forever, args=(.02,), daemon=True)
        thread.start()
        try:
            yield url, requests
        finally:
            server.shutdown()
            thread.join(timeout=2)


class Session(unittest.TestCase):
    def setUp(self):
        from compare import LM
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.home = Path(self.root.name)
        self.lm = Path(os.environ.get("LM_TEST_BIN_DIR", LM.parent)).resolve() / "lm"

    @contextmanager
    def client(self, url):
        env = dict(OPENAI_BASE_URL=url, OPENAI_MODEL="gpt-5.4", HOME=str(self.home))
        with subprocess.Popen([self.lm, "--headless", "--workspace", ".", "--allow-create"],
                              env=env, cwd=self.home, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
            try:
                yield proc
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_studio_model_switch(self):
        from compare import Terminal
        layout = self.home / "lumen-tui-preview" / "layout"
        layout.parent.mkdir()
        layout.write_text("Studio\n")
        env = dict(HOME=str(self.home), XDG_CONFIG_HOME=str(self.home), TERM="xterm-256color")
        # Serve in the background: macOS buffers little terminal output, so an
        # unread frame can block the app before it asks for the models.
        with replay(answer("REPLY_OK")) as (url, requests):
            command = [str(self.lm), "--chat", "--model", "gpt-demo-fast", "--base-url", url]
            with closing(Terminal(command, env)) as term:
                # Synchronize on actual paints, including the async layout and model list.
                term.read(b"LUMEN")
                os.write(term.fd, b"/model\r")
                term.read(b"gpt-demo-review")
                self.assertEqual(requests, [], "slash command reached the provider as a prompt")
                os.write(term.fd, b"\x1b[B\rhello\r")
                term.read(b"REPLY_OK")
                self.assertEqual([r["model"] for r in requests], ["gpt-demo-review"])
                self.assertIn("hello", json.dumps(requests[0]["input"]))

    def test_broken_pipe_prevents_buffered_tool_and_next_request(self):
        write = tool("write_file", path="out", content="no")
        with replay(delta("starting") + write, answer("done")) as (url, requests), self.client(url) as proc:
            self.assertTrue(select.select([proc.stdout], [], [], 5)[0])
            self.assertEqual(json.loads(proc.stdout.readline()), {"type": "ready"})
            proc.stdout.close()
            proc.stdin.write(b'{"prompt":"test"}\n')
            proc.stdin.close()
            self.assertNotEqual(proc.wait(timeout=5), 0)
            self.assertIn(b"Broken pipe", proc.stderr.read())
            self.assertFalse((self.home / "out").exists())
            self.assertEqual(len(requests), 1)

    def test_rejected_failed_and_successful_calls_have_one_event(self):
        text = '{"x":"y"}\n' * 4800 + "FINAL_MARKER"
        (self.home / "quotes").write_text(text)
        for name, args in [
            ("read_file", {"path": "../denied"}),
            ("read_file", {"path": "missing"}),
            ("read_file", {}),
            ("unavailable", {"path": "other"}),
            ("read_file", {"path": "quotes"}),
        ]:
            path = args.get("path", "")
            with (
                self.subTest(name=name, path=path),
                replay(tool(name, **args), answer("end")) as (url, requests),
                self.client(url) as proc,
            ):
                out, err = proc.communicate(b'{"prompt":"test"}\n', timeout=5)
                self.assertEqual(proc.returncode, 0, err)
                events = list(map(json.loads, out.splitlines()))
                self.assertEqual([e["type"] for e in events], ["ready", "tool", "delta", "done"])
                self.assertEqual(events[1], dict(type="tool", name=name, path=path, success=path == "quotes"))
                self.assertNotIn(b"FINAL_MARKER", out)
                if path == "quotes":
                    result = json.loads(requests[-1]["input"][-1]["output"])
                    self.assertEqual(result["result"], text)


if __name__ == "__main__":
    unittest.main()
