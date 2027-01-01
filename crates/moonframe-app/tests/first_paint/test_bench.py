"""First-paint driver regressions without a window, helper or network."""
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from bench import Bench
from fixture import Provider
from session import Session


class DriverTests(unittest.TestCase):
    def test_first_hidden_present_is_counted(self):
        frames = Mock(ring=[])
        frames.grab.return_value = (0, 0, "baseline")
        frames.count.return_value = 0
        driver = Bench(SimpleNamespace(window="window", frames=frames))
        driver.flush = Mock()
        driver.drawn = Mock(return_value=None)
        clock = 0
        events = []

        def sleep(seconds):
            nonlocal clock
            clock += round(seconds * 1e9)

        def send(text):
            if text == " Blueberry":
                events.append(clock + 16_000_000)
            return clock

        driver.turn = SimpleNamespace(text=send)
        driver.presents = lambda: events
        with patch("bench.time.sleep", sleep), patch("bench.now", lambda: clock):
            sent, before = driver.watch("unmapped_stream", 2, marker=" Blueberry")
        self.assertEqual(before, "baseline")
        self.assertEqual(sent, 1_000_000_000)
        self.assertEqual(driver.metrics[0]["present_attempts"], 1)

    def test_reject_cancelled_retry_on_both_transports(self):
        for transport in ("sse", "websocket"):
            with self.subTest(transport=transport):
                provider = Provider.__new__(Provider)
                provider.transport = transport
                provider.turns = queue.Queue()
                old = dict(role="user", content="Cancel trialold")
                new = dict(role="user", content=[dict(type="input_text", text="Next trialnew")])

                def enqueue(messages):
                    tool = dict(name="read_file")
                    body = dict(model="fixture-model")
                    if transport == "websocket":
                        body.update(type="response.create", input=messages, tools=[tool])
                    else:
                        body.update(stream=True, messages=messages, tools=[dict(function=tool)])
                    turn = SimpleNamespace(body=body)
                    provider.turns.put(turn)
                    return turn

                for messages in ([old], [new, old], [dict(role="assistant", content="trialnew")],
                                 [dict(role="user", content="trialnewer")]):
                    enqueue(messages)
                    with self.assertRaisesRegex(RuntimeError, "unexpected user prompt"):
                        provider.take("trialnew")
                current = enqueue([old, new])
                self.assertIs(provider.take("trialnew"), current)
                plain = enqueue([old])
                self.assertIs(provider.take("trialold"), plain)

    def make_session(self, root):
        simple = root / "apps/simple"
        simple.mkdir(parents=True)
        (simple / "moonframe.toml").touch()
        helper = root / "sheprd-acp"
        helper.touch()
        with patch.dict(os.environ, PAINT_DIR=str(root)), patch("session.ctypes.CDLL") as libc:
            libc.return_value.prctl.return_value = 0
            return Session("sheprd", root / "out", root, helper, root, "sse")

    def test_setup_failure_releases_provider_and_private_home(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as tmp, patch("session.Provider") as provider:
            root = Path(tmp)
            with patch.object(Path, "write_text", side_effect=OSError("disk full")):
                with self.assertRaisesRegex(OSError, "disk full"):
                    self.make_session(root)
            provider.return_value.close.assert_called_once()
            self.assertEqual(list(root.glob("h*")), [])

    def test_cleanup_survives_capture_failure(self):
        for primary in (False, True):
            with self.subTest(primary=primary), tempfile.TemporaryDirectory(dir="/tmp") as tmp, patch("session.Provider"):
                session = self.make_session(Path(tmp))
                session.save = Mock(side_effect=OSError("disk full"))
                session.frames = Mock(ring=[1])
                session.stop_processes = Mock()
                error = RuntimeError if primary else OSError
                with patch("sys.stderr"), self.assertRaisesRegex(error, "driver" if primary else "disk full"):
                    try:
                        if primary:
                            raise RuntimeError("driver failed")
                    finally:
                        session.close()
                session.frames.close.assert_called_once()
                session.stop_processes.assert_called_once()
                session.server.close.assert_called_once()
                self.assertTrue(session.log.closed)
                self.assertFalse(session.home.exists())

    def test_helper_without_lumen_fails_before_display_or_configuration(self):
        session = Session.__new__(Session)
        session.acp = "sheprd-acp"
        session.command = Mock(return_value='{"agents":[{"agent":"codex"}]}')
        session.desktop = Mock()
        session.manage = Mock()
        with self.assertRaisesRegex(RuntimeError, "Lumen"):
            session.start()
        session.desktop.assert_not_called()
        session.manage.assert_not_called()

    def test_standalone_checkout_requires_simple_integration(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            simple = root / "apps/simple"
            simple.mkdir(parents=True)
            (simple / "moonframe.toml").touch()
            helper = root / "sheprd-acp"
            helper.touch()
            with self.assertRaisesRegex(RuntimeError, "#974"):
                Session("simple", root / "out", root, helper, root, "sse")
            self.assertFalse((root / "out").exists())


class EvidenceTests(unittest.TestCase):
    def test_validation_survives_optimized_python(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            samples = []
            for i, phase in enumerate(("before_tool", "after_tool", "cancel", "visible_control")):
                start = (i + 1) * 10_000_000
                samples.append(dict(phase=phase, marker=phase, sent_ns=start, capture_start_ns=start + 1,
                                    captured_ns=start + 1_000_000, confirmed_ns=start + 2_000_000,
                                    gate_open_ns=start + 3_000_000, first_ms=1, verified_tool_call="paint-1"))
            for name in [s["marker"] for s in samples] + ["permission-1", "remapped", "cancelled"]:
                (folder / f"{name}.png").write_bytes(b"evidence")
            cancel = dict(phase="cancel", close_ms=1)
            hidden = dict(phase="unmapped_stream", present_attempts=0)
            good = dict(app="simple", transport="sse", complete=True, samples=samples, checks=[cancel, hidden])

            def check(data, error=None):
                (folder / "timings.json").write_text(json.dumps(data))
                for flags in ([], ["-O"]):
                    with self.subTest(flags=flags, error=error):
                        result = subprocess.run([sys.executable, *flags, Path(__file__).with_name("analyze.py"), folder],
                                                capture_output=True, text=True, timeout=10)
                        if error is None:
                            self.assertEqual(result.returncode, 0, result.stderr)
                            continue
                        self.assertNotEqual(result.returncode, 0)
                        self.assertIn(error, result.stderr)

            check(good)
            check(dict(good, complete=False), "incomplete run")
            check(dict(good, checks=[hidden]), "cancellation")
            check(dict(good, checks=[cancel, dict(hidden, present_attempts=1)]), "drew while unmapped")
            (folder / "remapped.png").unlink()
            check(good, "remapped.png")


if __name__ == "__main__":
    unittest.main()
