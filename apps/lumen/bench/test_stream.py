"""Offline contracts for the shared terminal fixture."""

from pathlib import Path
import tempfile
import json
import os
import select
import socket
import subprocess
import sys
import unittest

import stream


def setUpModule():
    if path := os.environ.get("LM_TEST_BIN_DIR"):
        stream.MOCK = Path(path).resolve() / "lm-mock"


class Streaming(unittest.TestCase):
    def test_startup_comparison_validates_all_apps_before_launch(self):
        result = subprocess.run(
            [sys.executable, "-B", Path(__file__).with_name("compare.py"), "lm", "unknown-client"],
            capture_output=True, text=True, timeout=5,
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("unknown app", result.stderr)
        self.assertEqual(result.stdout, "")

    def test_profiles_only_use_the_fixture_for_generation(self):
        from unittest.mock import patch
        for app in stream.APPS:
            with self.subTest(app=app), tempfile.TemporaryDirectory() as root, patch(
                "compare.shutil.which", return_value="/bin/client"
            ):
                command, env, _ = stream.client(app, root, 12345)
                if app == "lm":
                    self.assertEqual(command[-2:], ["--fixture-port", "12345"])
                    continue
                models = Path(root, ".pi/agent/models.json")
                config = " ".join(command) + str(env) + (models.read_text() if models.exists() else "")
                self.assertIn("http://127.0.0.1:12345", config)
                self.assertIn(stream.MODEL, config)

    def test_copilot_uses_local_responses_directly(self):
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as root, patch("compare.shutil.which", return_value="/bin/copilot"):
            command, env, _ = stream.client("copilot", root, 12345)
            self.assertEqual(command[0], "/bin/copilot")
            self.assertNotIn("--acp", command)
            self.assertEqual(env["COPILOT_PROVIDER_BASE_URL"], "http://127.0.0.1:12345/v1")
            self.assertEqual(env["COPILOT_PROVIDER_WIRE_API"], "responses")
            self.assertEqual(env["COPILOT_PROVIDER_TRANSPORT"], "http")
            self.assertEqual(env["COPILOT_MODEL"], stream.MODEL)
            self.assertEqual(env["COPILOT_OFFLINE"], "true")

    def test_copilot_marker_across_status_repaints(self):
        from types import SimpleNamespace
        try:
            import pyte
        except ImportError:
            self.skipTest("optional Copilot terminal dependencies missing")
        screen = pyte.Screen(92, 30)
        display = screen, pyte.ByteStream(screen)
        with tempfile.TemporaryFile() as source:
            source.write(b"\033[14;2HADGJM\033[30;12HWorking\033[14;7HPSV")
            source.seek(0)
            term = SimpleNamespace(fd=source.fileno())
            shown, = stream.wait(term, "ADGJMPSV", display=display)
            self.assertGreater(shown, 0)
            source.seek(0)
            source.write(b"\033[30;12HWorking")
            source.truncate()
            source.seek(0)
            with self.assertRaises(TimeoutError):
                stream.wait(term, "ADGJMPSV", display=display)

    def test_burst_and_paced_send_identical_event_streams(self):
        for app, route, field in [("lumen", "responses", "input"), ("claude", "messages", "messages")]:
            outputs = []
            for options in (["--burst"], ["--paced-ms", "5"]):
                with self.subTest(app=app, options=options), stream.mock_server(
                    app, 1, *options, "--control"
                ) as (server, hello):
                    prompt = hello["script"][0][0]
                    data = json.dumps({"model": stream.MODEL, "stream": True,
                                       field: [{"role": "user", "content": prompt}]}).encode()
                    with socket.create_connection(("127.0.0.1", hello["port"]), timeout=3) as conn:
                        conn.sendall(f"POST /v1/{route} HTTP/1.0\r\nContent-Length: {len(data)}\r\n\r\n".encode() + data)
                        output = bytearray()
                        while chunk := conn.recv(8192):
                            output.extend(chunk)
                    outputs.append(output)
                    server.stdin.write(b"S")
                    server.stdin.flush()
                    stats = stream.read_report(server)
                    self.assertEqual(stats["turn"], 1)
                    self.assertLess(stats["arrived"], stats["send_ns"])
                    if options[0] == "--paced-ms":
                        gaps = len(hello["answers"][0].split()) - 1
                        self.assertGreaterEqual(stats["span_ns"], gaps * 5_000_000)
            self.assertEqual(*outputs)

    def test_gate_over_real_loopback(self):
        for app, route, field in [("lm", "responses", "input"), ("claude", "messages", "messages")]:
            with self.subTest(app=app), stream.provider(app, 1) as (server, port, script):
                prompt, first, tail = script[0]
                data = json.dumps({"model": stream.MODEL, "stream": True,
                                   field: [{"role": "user", "content": prompt}]}).encode()
                with socket.create_connection(("127.0.0.1", port), timeout=3) as conn:
                    conn.sendall(f"POST /v1/{route} HTTP/1.0\r\nContent-Length: {len(data)}\r\n\r\n".encode() + data)
                    output = bytearray()
                    while first.encode() not in output:
                        chunk = conn.recv(8192)
                        self.assertTrue(chunk)
                        output.extend(chunk)
                    self.assertNotIn(tail.encode(), output)
                    self.assertFalse(select.select([conn], [], [], .05)[0])
                    server.stdin.write(b"R")
                    server.stdin.flush()
                    while chunk := conn.recv(8192):
                        output.extend(chunk)
                    self.assertIn(tail.encode(), output)
                    self.assertIn(b"response.completed" if app == "lm" else b"message_stop", output)
                server.stdin.write(b"S")
                server.stdin.flush()
                report = stream.read_report(server)
                self.assertEqual(report["turn"], 1)
                self.assertEqual(report["bytes"], len(data))
                self.assertGreater(report["first_ns"], 0)
                self.assertGreater(report["tail_ns"], 0)


if __name__ == "__main__":
    unittest.main()
