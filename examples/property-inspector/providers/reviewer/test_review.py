"""Exercise the actual child process over stdin and a private reviewer socket."""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import unittest


class Reviewer(unittest.TestCase):
    def test_decision_is_bound_to_the_visible_screen(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as directory:
            path = directory + "/review"
            with subprocess.Popen(
                [sys.executable, "-B", str(Path(__file__).with_name("review.py"))],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
                env=dict(os.environ, INSPECTOR_SOCKET=path),
            ) as child, socket.socket(socket.AF_UNIX) as peer:
                def read():
                    return json.loads(child.stdout.readline())

                def send(screen, op):
                    print(json.dumps({"message": dict(screen=screen, op=op)}),
                          file=child.stdin, flush=True)

                self.assertIn("Ready", read()["status"])
                self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)
                peer.settimeout(3)
                peer.connect(path)
                stream = peer.makefile("rb")

                def reply(expected, result):
                    self.assertEqual(json.loads(stream.readline()), expected)
                    peer.sendall((json.dumps(result) + "\n").encode())

                sheet = dict(revision="rev", generation=4,
                             choices=[dict(property="padding", undo=False)])
                send(read()["screen"], "read")
                reply(dict(review="properties"), sheet)
                first = read()["screen"]
                send(first, "padding")
                reply(dict(review="preview_property", revision="rev", generation=4,
                           property="padding", undo=False),
                      dict(ok=True, token=42, sample=dict(padding="large")))
                preview = read()
                self.assertNotIn("token", preview["preview"])
                send(first, "approve")
                send(preview["screen"], "reject")
                reply(dict(review="reject", token=42), dict(ok=True))
                reply(dict(review="properties"), sheet)
                rejected = read()
                self.assertIn("Rejected", rejected["status"])
                send(rejected["screen"], "padding")
                reply(dict(review="preview_property", revision="rev", generation=4,
                           property="padding", undo=False),
                      dict(ok=True, token=43, sample=dict(padding="large")))
                send(read()["screen"], "approve")
                reply(dict(review="approve", token=43), dict(ok=True, state="written"))
                reply(dict(review="properties"), dict(state="written"))
                self.assertIn("Written", read()["status"])
                child.stdin.close()
                self.assertEqual(child.wait(timeout=3), 0)
                stream.close()


if __name__ == "__main__":
    unittest.main()
