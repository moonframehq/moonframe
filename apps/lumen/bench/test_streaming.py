"""Live streaming, recovery, and retention checks through a real terminal."""

from threading import Event
import unittest

from test_session import answer, delta, tool
from test_terminal import TerminalDriver


class Streaming(TerminalDriver):
    def test_waiting_for_first_text_does_not_skip_rows_between_pages(self):
        release = Event()

        def hold(stream):
            release.wait(5)
            stream.write(answer("DONE"))

        with self.chat(hold, width=40, height=13):
            try:
                rows = [f"line-{i:02}" for i in range(12)]
                self.tmux("set-buffer", "\n".join(rows))
                self.tmux("paste-buffer", "-p")
                self.keys("Enter")
                self.expect(*rows[8:], "• • •", "Working")
                for key, start in [("PPage", 4), ("PPage", 0), ("NPage", 4), ("NPage", 8)]:
                    self.keys(key)
                    self.expect(*rows[start:start + 4])
            finally:
                release.set()
            self.expect("DONE", "Ask Lumen")

    def test_escape_after_rejected_paste_protects_the_reply_and_draft(self):
        release = Event()

        def hold(stream):
            stream.write(delta("PARTIAL"))
            release.wait(5)
            stream.write(answer(" FINISHED", prefix="PARTIAL"))

        with self.chat(hold, answer("FOLLOW_UP"), width=40, height=13) as requests:
            try:
                self.keys("go", "Enter")
                self.expect("PARTIAL")
                self.keys("drft", "Left", "Left")
                self.tmux("set-buffer", "bad\x07paste")
                self.tmux("paste-buffer", "-p")
                self.expect("Control code")
                self.keys("Escape")
                self.expect("Paste ignored", "dr▏ft")
            finally:
                release.set()
            self.expect("PARTIAL FINISHED", "dr▏ft")
            self.keys("Enter", "a", "Enter")
            self.expect("FOLLOW_UP")
            self.assertEqual(requests[1]["input"][-1]["content"][0]["text"], "draft")

    def test_f5_from_model_error_reloads_cached_list_and_preserves_cursor(self):
        models = ["gpt-demo-fast", "old-model"]
        with self.chat(404, answer("DONE"), models=models, width=40, height=13) as requests:
            self.keys("C-k")
            self.expect("old-model")
            self.keys("Escape")
            self.expect("Ask Lumen")
            self.keys("drft", "Enter")
            self.expect("Model unavailable", "F5 to refresh")
            models[:] = ["new-model"]
            self.keys("C-r", "Left", "Left", "F5")
            frame = self.expect("new-model", "Choose a model")
            self.assertNotIn("old-model", frame)
            self.keys("Enter")
            self.expect("dr▏ft", "new-model")
            self.assertEqual(len(requests), 1)
            self.keys("a", "Enter")
            self.expect("DONE")
            self.assertEqual(requests[1]["model"], "new-model")
            self.assertEqual(requests[1]["input"][-1]["content"][0]["text"], "draft")

    def test_fragmented_unicode_arrives_while_resizing_and_editing(self):
        release = Event()

        def stream(output):
            output.write(delta("cafe"))
            release.wait(5)
            # Split a grapheme over events, then a UTF-8 character over writes.
            tail = answer("\u0301 界 fin", prefix="cafe")
            split = tail.index("界".encode())
            output.write(tail[:split + 1])
            output.write(tail[split + 1:split + 2])
            output.write(tail[split + 2:])

        with self.chat(stream, answer("DONE")) as requests:
            try:
                self.keys("first", "Enter")
                self.expect("cafe")
                self.tmux("resize-window", "-x", "40", "-y", "13")
                self.keys("new drft", "Left", "Left")
                self.expect("new dr▏ft", "Working")
            finally:
                release.set()
            self.expect("cafe\u0301 界 fin", "new dr▏ft", "Enter send")
            self.keys("a", "Enter")
            self.expect("DONE")
            previous, current = requests[1]["input"][-2:]
            self.assertEqual(previous["content"][0]["text"], "cafe\u0301 界 fin")
            self.assertEqual(current["content"][0]["text"], "new draft")

    def test_cut_stream_preserves_completed_history_and_restores_exact_input(self):
        prompt = "check café\n\t東京"
        with self.chat(answer("SUCCESS"), delta("PARTIAL"), answer("RECOVERED")) as requests:
            self.keys("first", "Enter")
            self.expect("SUCCESS", "Ask Lumen")
            self.tmux("set-buffer", prompt)
            self.tmux("paste-buffer", "-p", "-r")
            self.keys("Enter")
            self.expect("PARTIAL", "interrupted", "Ctrl+R restore prompt")
            self.keys("C-r")
            self.expect("check café↵→東京▏")
            self.assertEqual(len(requests), 2)
            self.keys("!", "Enter")
            self.expect("RECOVERED", "Ask Lumen")
            self.assertEqual(len(requests), 3)
            self.assertEqual(requests[2]["input"][:-1], requests[1]["input"][:-1])
            self.assertEqual(requests[2]["input"][-1]["content"][0]["text"], prompt + "!")

    def test_failure_in_history_does_not_displace_reader_or_draft(self):
        release = Event()

        def interrupted(stream):
            stream.write(delta("".join(f"row {i:04}\n" for i in range(100)) + "PARTIAL"))
            release.wait(5)

        with self.chat(interrupted, answer("RECOVERED"), width=40, height=13) as requests:
            try:
                self.keys("go", "Enter")
                self.expect("PARTIAL")
                self.keys("Home", "drft", "Left", "Left")
                self.expect("row 0000", "dr▏ft", "History")
            finally:
                release.set()
            self.expect("row 0000", "dr▏ft", "Interrupted · End to view")
            self.keys("C-r", "a", "End")
            self.expect("interrupted", "dra▏ft")
            self.keys("Enter")
            self.expect("RECOVERED")
            self.assertEqual(requests[1]["input"][-1]["content"][0]["text"], "draft")

    def test_failure_behind_a_pane_is_announced(self):
        release = Event()

        def interrupted(stream):
            stream.write(delta("PARTIAL"))
            release.wait(5)

        panel = tool("panel", id="job", title="Job", rows=[dict(kind="text", text="Plan")])
        with self.chat(panel, interrupted, width=40, height=13):
            try:
                self.keys("run", "Enter")
                self.expect("PARTIAL")
                self.keys("F3")
                self.expect("Plan", "Working")
            finally:
                release.set()
            self.expect("Plan", "Interrupted · Esc to view")
            self.keys("Escape")
            self.expect("interrupted", "Ctrl+R restore prompt")

    def test_switch_model_after_rejection_without_resending(self):
        with self.chat(404, answer("RECOVERED")) as requests:
            self.keys("question", "Enter")
            self.expect("Model unavailable", "Ctrl+R restore prompt")
            self.keys("C-r", "C-k")
            self.expect("gpt-demo-review")
            self.keys("Down", "Enter")
            self.expect("question▏", "gpt-demo-review")
            self.assertEqual(len(requests), 1)
            self.keys("Enter")
            self.expect("RECOVERED")
            self.assertEqual(requests[1]["model"], "gpt-demo-review")
            self.assertEqual(requests[0]["input"], requests[1]["input"])

    def test_rate_limit_wait_can_be_cancelled(self):
        with self.chat(429, answer("RECOVERED")) as requests:
            self.keys("first", "Enter")
            self.expect("Rate limit", "retrying")
            self.keys("Escape")
            self.expect("Stopped", "Ctrl+R restore prompt")
            self.keys("second", "Enter")
            self.expect("RECOVERED")
            self.assertEqual(len(requests), 2)
            self.assertEqual(requests[1]["input"][-1]["content"][0]["text"], "second")

    def test_rate_limit_clears_on_success_without_duplicating_history(self):
        with self.chat(429, answer("SUCCESS"), answer("DONE"), width=40, height=13) as requests:
            self.keys("original", "Enter")
            self.expect("Rate limit", "retrying", "Esc stop")
            self.keys("followup")
            frame = self.expect("SUCCESS", "followup▏", "Enter send")
            self.assertNotIn("retrying", frame)
            self.assertEqual(requests[0]["input"], requests[1]["input"])
            self.keys("Enter")
            self.expect("DONE")
            turns = [m["content"][0]["text"] for m in requests[-1]["input"]]
            self.assertEqual(turns, ["original", "SUCCESS", "followup"])

    def test_error_diagnostics_stay_private_and_next_turn_works(self):
        for status, marker in [(401, "authentication failed"), (403, "access denied"),
                               (500, "interrupted"), (b"data: invalid\n\n", "invalid response")]:
            with self.subTest(status=status), self.chat(status, answer("RECOVERED")) as requests:
                self.keys("failed", "Enter")
                frame = self.expect(marker, "Ctrl+R restore prompt")
                self.assertNotIn("private-diagnostic", frame)
                self.keys("fresh", "Enter")
                self.expect("RECOVERED")
                self.assertEqual(len(requests), 2)
                self.assertNotIn("failed", str(requests[1]["input"]))

    def test_history_eviction_and_resize_during_stream(self):
        release = Event()
        first = "".join(f"row {i:05}\n" for i in range(180))
        rest = "".join(f"row {i:05}\n" for i in range(180, 12000)) + "COMPLETE"

        def stream(output):
            output.write(delta(first))
            release.wait(5)
            output.write(answer(rest, prefix=first))

        with self.chat(stream, width=40, height=13):
            try:
                self.keys("long", "Enter")
                self.expect("row 00179")
                self.keys("Home", "follow up")
                frame = self.expect("row 00000", "History")
                self.assertNotIn("Older rows discarded", frame)
            finally:
                release.set()
            self.expect("Older rows discarded", "row 03809", "follow up▏")
            self.tmux("resize-window", "-x", "92", "-y", "18")
            self.expect("Older rows discarded", "row 03809", "row 03817")
            self.keys("End")
            frame = self.expect("COMPLETE", "row 11999", "follow up▏")
            self.assertNotIn("Older rows discarded", frame)


if __name__ == "__main__":
    unittest.main()
