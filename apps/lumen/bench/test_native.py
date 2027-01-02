"""Native harness contract tests. No helper, network or installed agents needed."""

from io import BytesIO
import json
from types import SimpleNamespace
import unittest

import native
import stream


def transcript(*messages):
    proc = SimpleNamespace(stdin=BytesIO())
    for msg in messages:
        native.send(proc, msg, framed=True)
    return SimpleNamespace(stdout=BytesIO(proc.stdin.getvalue()), stdin=BytesIO())


def event(kind, **fields):
    return dict(method="session.event", params=dict(sessionId="fake", event=dict(type=kind, data=fields)))


class Native(unittest.TestCase):
    def test_environment_is_the_only_source_of_the_provider(self):
        url = "http://127.0.0.1:45432/v1"
        env = dict(HOME="/tmp/isolated", **stream.copilot_env(url))
        proc = transcript(dict(id=1, result=dict(sessionId="fake")))
        self.assertEqual(native.copilot_session(proc, env), "fake")
        packet = json.loads(proc.stdin.getvalue().split(b"\r\n\r\n", 1)[1])
        params = packet["params"]
        self.assertEqual(env["COPILOT_OFFLINE"], "true")
        self.assertEqual(params["inference"]["providers"], [
            dict(name="fixture", baseUrl=url, wireApi="responses", transport="http", type="openai")
        ])
        self.assertEqual(params["model"], "fixture/" + stream.MODEL)
        self.assertTrue(params["streaming"])

    def test_copilot_waits_for_idle_and_rejects_unexpected_tools(self):
        ack = dict(id=2, result=dict(messageId="turn"))
        first = event("assistant.message_delta", deltaContent="Hello")
        tail = event("assistant.message_delta", deltaContent=" world")
        idle = event("session.idle")
        proc = transcript(ack, first, tail, idle)
        self.assertEqual(list(native.copilot_turn(proc, "fake", 1, "test")), ["Hello", " world"])
        for events in ((first, idle), (ack, first), (ack, event("tool.execution_start"), idle),
                       (ack, event("session.error")), (ack, event("session.idle", aborted=True))):
            with self.assertRaises(ValueError):
                list(native.copilot_turn(transcript(*events), "fake", 1, "test"))

    def test_lumen_requires_consistent_final_text(self):
        for final in ("Hi", "different"):
            frames = [dict(type="delta", text="Hi"), dict(type="done", text=final)]
            output = b"".join(json.dumps(frame).encode() + b"\n" for frame in frames)
            proc = SimpleNamespace(stdout=BytesIO(output), stdin=BytesIO())
            if final == "Hi":
                self.assertEqual(list(native.lumen_turn(proc, "test")), ["Hi"])
                self.assertEqual(json.loads(proc.stdin.getvalue()), {"prompt": "test"})
            else:
                with self.assertRaises(ValueError):
                    list(native.lumen_turn(proc, "test"))

    def test_copilot_read_permission_is_scoped_to_one_file(self):
        path = "/home/test/run/sample-001.txt"
        for kind, target in [("write", path), ("read", path + ".other"), ("read", path)]:
            request = event("permission.requested", requestId="read",
                            permissionRequest=dict(kind=kind, path=target))
            proc = transcript(dict(id=2, result=dict(messageId="turn")), request,
                              event("tool.execution_start", toolName="view", toolCallId="call_1",
                                    arguments={"path": "sample-001.txt"}),
                              event("tool.execution_complete", toolCallId="call_1", success=True),
                              event("session.idle"))
            events = native.copilot_turn(proc, "fake", 1, "test", path)
            if target == path and kind == "read":
                self.assertEqual(list(events), [])
                self.assertIn(b"approve-once", proc.stdin.getvalue())
            else:
                with self.assertRaises(ValueError):
                    list(events)
                self.assertNotIn(b"approve-once", proc.stdin.getvalue())

    def test_lumen_requires_exactly_one_successful_read_of_the_requested_file(self):
        tool = dict(type="tool", name="read_file", path="sample-001.txt", success=True)
        for calls in ([], [tool, tool], [dict(tool, path="other")], [dict(tool, success=False)], [tool]):
            frames = calls + [dict(type="delta", text="hi"), dict(type="done", text="hi")]
            binary = b"".join(json.dumps(event).encode() + b"\n" for event in frames)
            proc = SimpleNamespace(stdout=BytesIO(binary), stdin=BytesIO())
            turn = native.lumen_turn(proc, "test", "/root/sample-001.txt")
            if calls == [tool]:
                self.assertEqual(list(turn), ["hi"])
            else:
                with self.assertRaises(ValueError):
                    list(turn)

    def test_unmatched_or_repeated_completion_is_invalid(self):
        read = native.Read("/tmp/sample-001.txt")
        read.start("id", "sample-001.txt")
        with self.assertRaises(ValueError):
            read.finish("wrong", True)
        read.finish("id", True)
        with self.assertRaises(ValueError):
            read.finish("id", True)

    def test_pi_checks_termination(self):
        for reason in ("stop", "error"):
            frames = [dict(type="response", command="prompt", success=True),
                      dict(type="message_update", assistantMessageEvent=dict(type="text_delta", delta="Hi")),
                      dict(type="agent_end", messages=[dict(stopReason=reason)])]
            output = b"".join(json.dumps(frame).encode() + b"\n" for frame in frames)
            proc = SimpleNamespace(stdout=BytesIO(output), stdin=BytesIO())
            if reason == "stop":
                self.assertEqual(list(native.pi_turn(proc, "test")), ["Hi"])
            else:
                with self.assertRaises(ValueError):
                    list(native.pi_turn(proc, "test"))


if __name__ == "__main__":
    unittest.main()
