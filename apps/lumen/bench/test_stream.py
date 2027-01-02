"""Offline contracts for the shared terminal fixture."""

from pathlib import Path
import tempfile
import threading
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

    def test_identical_text_and_gate_for_both_protocols(self):
        for adapter in (None, stream.messages):
            gate = threading.Event()
            stream_events = stream.events(1, gate)
            if adapter:
                stream_events = adapter(stream_events)
            parts = []
            for kind, fields in stream_events:
                if kind == "content_block_delta":
                    parts.append(fields["delta"]["text"])
                elif kind == "response.output_text.delta":
                    parts.append(fields["delta"])
                if len(parts) == 1:
                    gate.set()
            self.assertEqual(parts, list(stream.script(1)[1:]))
            self.assertEqual(kind, "message_stop" if adapter else "response.completed")

    def test_no_tail_without_first_output(self):
        from unittest.mock import Mock
        gate = Mock()
        gate.wait.return_value = False
        with self.assertRaises(TimeoutError):
            list(stream.events(1, gate))

    def test_history_must_include_the_complete_prior_reply(self):
        prompt, first, last = stream.script(1)
        history = [dict(role="user", content=prompt),
                   dict(role="assistant", content=[dict(type="text", text=first+last)]),
                   dict(role="user", content=stream.script(2)[0])]
        stream.check_history(history, 2)
        history[1]["content"] = first
        with self.assertRaises(ValueError):
            stream.check_history(history, 2)


if __name__ == "__main__":
    unittest.main()
