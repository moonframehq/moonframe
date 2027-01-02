"""Offline contracts for the shared terminal fixture."""

from pathlib import Path
import tempfile
import json
import select
import socket
import unittest

import stream


class Streaming(unittest.TestCase):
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
