"""The self-hosted runners' RUSTC_WRAPPER (ci-sccache-wrap.sh): sccache while
the shared cache answers, the compiler itself otherwise, and the cache's keys
never in the environment of a compiler it runs directly."""

import http.server
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import threading
import unittest

WRAPPER = Path(__file__).resolve().parent / "ci-sccache-wrap.sh"
REPORT = ('echo "{} $* key=${{AWS_SECRET_ACCESS_KEY:-none}} '
          'ignore=${{SCCACHE_IGNORE_SERVER_IO_ERROR:-0}}"')


class Garage(http.server.BaseHTTPRequestHandler):
    """Turns away a request without keys, as the cache does."""

    def do_GET(self):
        self.server.asked += 1
        self.send_response(403)
        self.end_headers()

    def log_message(self, *args):
        pass


class SccacheWrap(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.settings = self.home / ".config/sccache-aws.env"
        self.settings.parent.mkdir()
        self.script(".local/bin/sccache", REPORT.format("sccache"))
        self.rustc = self.script("rustc", REPORT.format("rustc"))

    def script(self, name, body):
        path = self.home / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"#!/bin/sh\n{body}\n")
        path.chmod(0o755)
        return path

    def garage(self):
        server = http.server.HTTPServer(("127.0.0.1", 0), Garage)
        server.asked = 0
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.point_at(server.server_port)
        return server

    def point_at(self, port):
        self.settings.write_text("AWS_ACCESS_KEY_ID=id\nAWS_SECRET_ACCESS_KEY=secret\n"
                                 f"SCCACHE_ENDPOINT=http://127.0.0.1:{port}\n")

    def nothing_listening(self):
        with socket.socket() as taken:
            taken.bind(("127.0.0.1", 0))
            port = taken.getsockname()[1]
        self.point_at(port)

    def wrap(self, *args, wrapper=WRAPPER):
        path = f"{self.home}{os.pathsep}{os.environ['PATH']}"
        return subprocess.run([wrapper, *args], capture_output=True, text=True, timeout=20,
                              env={"HOME": str(self.home), "TMPDIR": str(self.home),
                                   "PATH": path, "no_proxy": "*"})

    def test_a_cache_that_answers_is_used(self):
        self.garage()
        result = self.wrap(self.rustc, "-vV")
        self.assertEqual(result.stdout, f"sccache {self.rustc} -vV key=secret ignore=1\n")

    def test_a_cache_that_is_down_leaves_the_compiler(self):
        self.nothing_listening()
        result = self.wrap(self.rustc, "-vV")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "rustc -vV key=none ignore=1\n")
        self.assertIn("compiling without the cache", result.stderr)

    def test_installed_as_sccache_it_takes_the_cc_crates_compilers(self):
        """The cc crate wraps C and C++ only with a file named sccache, and
        names the compiler without its path."""
        installed = self.home / ".local/lib/sccache-wrap/sccache"
        installed.parent.mkdir(parents=True)
        shutil.copy(WRAPPER, installed)
        self.script("cc", REPORT.format("cc"))
        server = self.garage()
        self.assertEqual(self.wrap("cc", "-c", wrapper=installed).stdout,
                         "sccache cc -c key=secret ignore=1\n")
        server.shutdown()
        self.nothing_listening()
        self.assertEqual(self.wrap("cc", "-c", wrapper=installed).stdout,
                         "cc -c key=none ignore=1\n")

    def test_a_cache_found_down_is_not_asked_again_for_a_minute(self):
        self.nothing_listening()
        self.wrap(self.rustc)
        server = self.garage()
        self.assertTrue(self.wrap(self.rustc).stdout.startswith("rustc "))
        self.assertEqual(server.asked, 0)
        marker, = self.home.glob("sccache-wrap-down-*")
        os.utime(marker, (0, 0))
        self.assertTrue(self.wrap(self.rustc).stdout.startswith("sccache "))

    def test_missing_settings_leave_the_compiler(self):
        result = self.wrap(self.rustc, "-vV")
        self.assertEqual(result.stdout, "rustc -vV key=none ignore=0\n")

    def test_a_failed_compile_stays_failed(self):
        self.nothing_listening()
        self.script("rustc", "exit 3")
        self.assertEqual(self.wrap(self.rustc).returncode, 3)

    def test_sccaches_own_commands_reach_it_while_the_cache_is_down(self):
        self.nothing_listening()
        self.assertTrue(self.wrap("--show-stats").stdout.startswith("sccache --show-stats "))


if __name__ == "__main__":
    unittest.main()
