"""Linux lifecycle tests. No compositor, host display or network required."""
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import contextmanager
from pathlib import Path

from supervisor import Generation, Supervisor


@unittest.skipUnless(sys.platform == "linux", "requires Linux pidfds and SO_PEERCRED")
class Lifecycle(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.display = self.root / "wayland-0"
        self.binary = self.root / "wm"
        # A real separate peer. Keep every accepted connection open so that
        # a stale stdin cannot masquerade as a new connection in this test.
        self.river = subprocess.Popen(
            [sys.executable, "-I", "-c", """
import socket
listener = socket.socket(socket.AF_UNIX)
listener.bind('wayland-0')
listener.listen()
open('ready', 'w').close()
clients = []
while True:
    client, _ = listener.accept()
    clients.append(client)
    client.sendall(bytes([len(clients)]))
"""], cwd=self.root, stdin=subprocess.DEVNULL)
        self.addCleanup(self.stop_peer)
        self.wait((self.root / "ready").exists)
        self.manager = Supervisor(self.binary, self.river, self.display, self.root)

    def stop_peer(self):
        self.river.kill()
        self.river.wait(timeout=3)

    def fixture(self, body):
        self.binary.write_text(f"#!{sys.executable} -I\n" + """
import os, signal, sys
assert 'WAYLAND_DISPLAY' not in os.environ and 'WAYLAND_SOCKET' not in os.environ
connection = os.read(0, 1)[0]
""" + body)
        self.binary.chmod(0o700)

    def wait(self, predicate):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if value := predicate():
                return value
            time.sleep(0.01)
        self.fail("timed out waiting for child")

    def ready(self, number):
        def seen():
            gen = self.manager.current
            if gen and gen.number == number and gen.log.read_text().strip() == str(number):
                return gen
        return self.wait(seen)

    def test_fresh_socket_and_stale_request(self):
        self.fixture("print(connection, flush=True)\nsignal.pause()")
        with self.manager as manager:
            old = self.ready(1)
            self.assertFalse(manager.terminate(Generation(old.number, old.pid, old.log)))
            self.assertTrue(manager.terminate(old))
            self.assertFalse(manager.terminate(old))
            fresh = self.ready(2)
            self.assertFalse(manager.terminate(old))
            self.assertIs(manager.current, fresh)
        self.assertEqual(manager.result, "shutdown")
        self.assertIsNone(manager.current)
        self.assertIsNone(self.river.poll())

    def test_clean_exit_does_not_restart(self):
        self.fixture("sys.exit(0)")
        with self.manager as manager:
            self.assertEqual(self.wait(lambda: manager.result), "finished")
        self.assertFalse((self.root / "wm-2.log").exists())

    def test_repeated_failure_has_total_budget_and_backoff(self):
        self.fixture("print(connection)\nsys.exit(1)")
        start = time.monotonic()
        with self.manager as manager:
            self.assertEqual(self.wait(lambda: manager.result), "exhausted")
        self.assertGreaterEqual(time.monotonic() - start, sum(manager.delays))
        count = len(manager.delays) + 1
        self.assertEqual(sorted(p.read_text().strip() for p in self.root.glob("wm-*.log")),
                         [str(n) for n in range(1, count + 1)])

    @contextmanager
    def backoff(self):
        self.fixture("sys.exit(1)")
        self.manager.delays = (5,)
        with self.manager as manager:
            self.wait(lambda: (self.root / "wm-1.log").exists() and
                      "retired=1" in (self.root / "supervisor.log").read_text())
            yield manager

    def test_shutdown_interrupts_backoff(self):
        with self.backoff() as manager:
            start = time.monotonic()
        self.assertLess(time.monotonic() - start, 3)
        self.assertEqual(manager.result, "shutdown")
        self.assertFalse((self.root / "wm-2.log").exists())

    def test_compositor_loss_interrupts_backoff(self):
        with self.backoff() as manager:
            self.river.kill()
            self.assertEqual(self.wait(lambda: manager.result), "compositor-lost")
        self.assertFalse((self.root / "wm-2.log").exists())

    def test_shutdown_reaps_uncooperative_wm(self):
        self.fixture("signal.signal(signal.SIGTERM, signal.SIG_IGN)\n"
                     "print(connection, flush=True)\nsignal.pause()")
        with self.manager as manager:
            self.ready(1)
        self.assertEqual(manager.result, "shutdown")
        self.assertIn("retired=1 status=-9", (self.root / "supervisor.log").read_text())

    def test_replaced_socket_is_rejected_while_original_peer_lives(self):
        self.fixture("print(connection, flush=True)\nsignal.pause()")
        with self.manager as manager, socket.socket(socket.AF_UNIX) as imposter:
            old = self.ready(1)
            self.display.unlink()
            imposter.bind(str(self.display))
            imposter.listen()
            self.assertTrue(manager.terminate(old))
            self.assertEqual(self.wait(lambda: manager.result), "wrong-peer")
        self.assertFalse((self.root / "wm-2.log").exists())


if __name__ == "__main__":
    unittest.main()
