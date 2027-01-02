"""Drive a real lm through an isolated tmux server and check the provider's view.

Run with python3 -B bench/test_terminal.py -v after building lm with headless.
Uses only Python's standard library and tmux. LM_TEST_BIN_DIR can point to a
directory containing a different lm build or a same-machine SSH wrapper.
"""

from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from threading import Event
import time
import unittest

from test_session import answer, delta, replay, tool


@unittest.skipUnless(shutil.which("tmux"), "tmux required for terminal walkthroughs")
class TerminalDriver(unittest.TestCase):
    def tmux(self, *args, check=True):
        return subprocess.run(
            ["tmux", "-S", str(self.home / "socket"), "-f", "/dev/null", *args],
            cwd=self.home, env=self.env, check=check, text=True,
            capture_output=True, timeout=5,
        ).stdout

    def keys(self, *keys):
        self.tmux("send-keys", "--", *keys)

    def expect(self, *markers):
        deadline = time.monotonic() + 4
        while True:
            frame = self.tmux("capture-pane", "-p")
            if all(marker in frame for marker in markers):
                return frame
            if time.monotonic() >= deadline:
                self.fail(f"Waiting for {markers!r} in\n{frame}")
            time.sleep(.025)

    @contextmanager
    def chat(self, *batches, theme="Studio", width=92, height=24, check_exit=False, binary=None,
             workspace=False, allow_create=False, models=None):
        with tempfile.TemporaryDirectory() as root, replay(*batches, models=models) as (url, requests):
            self.home = Path(root)
            self.env = dict(PATH=os.environ["PATH"], HOME=root, XDG_CONFIG_HOME=root, LANG="C.UTF-8")
            layout = self.home / "lumen-tui-preview" / "layout"
            layout.parent.mkdir()
            layout.write_text(theme + "\n")
            default = Path(__file__).resolve().parents[1] / "target/release"
            lm = binary.resolve() if binary else Path(os.environ.get("LM_TEST_BIN_DIR", default)).resolve() / "lm"
            command = [str(lm), "--chat", "--base-url", url, "--model", "gpt-demo-fast"]
            if workspace:
                self.workspace = self.home / "workspace"
                self.workspace.mkdir()
                command.extend(["--workspace", str(self.workspace)])
            if allow_create:
                command.append("--allow-create")
            if check_exit:
                # tmux can lose pane_dead_status on PTY close. Keep the parent
                # shell alive and check the terminal it gets back from lm.
                shell = """
                    before=$(stty -g) || exit 1
                    "$@"
                    echo "Exited with $?"
                    if [ "$before" = "$(stty -g)" ]; then echo "Terminal restored"; fi
                    read -r line
                """
                command = ["/bin/sh", "-c", shell, "walkthrough", *command]
            self.tmux("new-session", "-d", "-x", str(width), "-y", str(height), *command)
            try:
                self.expect("New conversation")
                yield requests
            finally:
                self.tmux("kill-server", check=False)


class Terminal(TerminalDriver):
    def test_correct_a_typo(self):
        with self.chat(answer("DONE")) as requests:
            self.keys("explan", "Left", "i", "Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], "explain")

    def test_tiny_split_preserves_draft_and_ignores_hidden_input(self):
        with self.chat(answer("DONE")) as requests:
            self.keys("hello", "Left")
            self.expect("hell▏o")
            self.tmux("resize-window", "-x", "31", "-y", "10")
            self.expect("40×13")
            self.tmux("set-buffer", "accidental paste")
            self.tmux("paste-buffer", "-p")
            self.keys("hidden", "Enter")
            self.tmux("resize-window", "-x", "40", "-y", "13")
            self.expect("hell▏o")
            self.keys("End", "!", "Enter")
            self.expect("DONE")
            self.assertEqual(len(requests), 1)
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], "hello!")

    def test_pane_removal_does_not_turn_help_into_quit(self):
        release = Event()

        def remove(stream):
            release.wait(5)
            stream.write(tool("panel", sequence=2, id="task", title="Tasks", rows=[]))

        panel = tool("panel", id="task", title="Tasks", rows=[dict(kind="text", text="Look up")])
        with self.chat(panel, remove, answer("FINISHED")):
            try:
                self.keys("run", "Enter")
                self.expect("Look up")
                self.keys("/", "Down", "Down", "Down")
                self.expect("› /help")
            finally:
                release.set()
            self.expect("FINISHED", "› /help")
            self.keys("Enter")
            self.expect("Keyboard shortcuts")

    def test_exact_model_id_wins_over_differently_cased_alternatives(self):
        models = ["vendor/Fast", "vendor/fast", "vendor/Faster"]
        with self.chat(answer("DONE"), models=models, width=40, height=13) as requests:
            self.keys("/model vendor/Fast", "Enter")
            self.expect("›   vendor/Fast", "1 / 3")
            self.keys("Enter", "go", "Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["model"], "vendor/Fast")

    def test_model_paging_tracks_visible_rows_and_keeps_the_editor(self):
        models = [f"model-{i:02}" for i in range(21)]
        with self.chat(answer("DONE"), models=models, width=40, height=13) as requests:
            self.keys("drft", "Left", "Left", "C-k")
            self.expect("PgUp/Dn", "1 / 21")
            self.keys("NPage")
            self.expect("›   model-04", "5 / 21")
            self.tmux("resize-window", "-x", "86", "-y", "26")
            self.expect("model-07", "5 / 21")
            self.keys("NPage")
            self.expect("›   model-12", "13 / 21")
            self.keys("End")
            self.expect("›   model-20", "21 / 21")
            self.keys("Home", "NPage", "PPage")
            self.expect("›   model-00", "1 / 21")
            self.keys("model-1", "Home")
            self.expect("▏model-1", "1 / 10")
            self.keys("End", "NPage")
            self.expect("model-1▏", "›   model-18")
            self.keys("Enter", "a", "Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["model"], "model-18")
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], "draft")

    def test_shortcuts_consume_the_command_menu_before_prompt_recovery(self):
        with self.chat(delta("PARTIAL"), answer("RECOVERED"), width=40, height=13) as requests:
            self.keys("original", "Enter")
            self.expect("Ctrl+R restore")
            self.keys("C-p", "C-k")
            self.expect("gpt-demo-review")
            self.keys("Down", "Enter")
            self.expect("gpt-demo-review", "Ctrl+R restore")
            self.keys("/pane", "Enter")
            self.expect("No pane yet")
            self.keys("C-r")
            self.expect("original▏", "Enter send")
            self.assertEqual(len(requests), 1)
            self.keys("Enter")
            self.expect("RECOVERED")
            self.assertEqual(requests[1]["model"], "gpt-demo-review")

    def test_edit_model_filter_and_keep_draft_cursor(self):
        with self.chat(answer("DONE"), width=40, height=13) as requests:
            self.keys("drft", "Left", "Left", "C-k", "wrong")
            self.expect("No matching models", "Ctrl+U")
            self.keys("C-u", "revew", "Left", "Left", "i")
            self.expect("revi▏ew", "gpt-demo-review")
            self.keys("Enter", "a", "Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["model"], "gpt-demo-review")
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], "draft")

    def test_long_models_remain_distinguishable_and_send_full_id(self):
        prefix = "gateway/team/production/assistant-2026-"
        models = [prefix + "fast", prefix + "review"]
        for theme in ["Bare", "Dusk", "Paper", "Studio"]:
            with self.subTest(theme=theme), self.chat(answer("DONE"), theme=theme, width=40,
                                                     height=13, models=models) as requests:
                self.keys("C-k")
                self.expect("2026-fast", "2026-review", "…")
                self.keys("Down", "Enter")
                self.expect("-review", "No files", "Ask Lumen")
                self.keys("hello", "Enter")
                self.expect("DONE")
                self.assertEqual(requests[0]["model"], models[1])

    def test_clipped_draft_marks_both_edges_without_changing_text(self):
        text = "start " + "abcdefghij" * 8 + " finish"
        with self.chat(answer("DONE"), width=40, height=13) as requests:
            self.keys(text, "C-a")
            self.expect("▏start ", "…")
            self.keys(*(["Right"] * 45))
            frame = self.expect("›…", "▏")
            self.assertEqual(frame.count("…"), 2)
            self.keys("C-e")
            self.expect("›…", "finish▏")
            self.keys("Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], text)

    def test_model_switch_while_streaming_only_changes_the_next_turn(self):
        release = Event()

        def hold(stream):
            stream.write(delta("WORKING"))
            release.wait(5)
            stream.write(answer(" DONE", prefix="WORKING"))

        with self.chat(hold, answer("SECOND"), width=40, height=13) as requests:
            try:
                self.keys("C-k")
                self.expect("gpt-demo-review")
                self.keys("Escape")
                self.expect("Ask Lumen")
                self.keys("begin", "Enter")
                self.expect("WORKING")
                self.keys("C-k", "Down", "Enter")
                self.expect("gpt-demo-fast", "Next gpt-demo-review", "WORKING")
                self.keys("/theme", "Enter", "x")
                self.expect("No match · Esc close")
                self.keys("Escape")
                self.expect("Working · Esc to stop", "Next gpt-demo-review")
                self.keys("/model missing", "Escape")
                self.expect("Draft your next message", "Working · Esc to stop")
            finally:
                release.set()
            frame = self.expect("WORKING DONE", "Ask Lumen", "gpt-demo-review")
            self.assertNotIn("Next ", frame)
            self.keys("another", "Enter")
            self.expect("SECOND")
            self.assertEqual([r["model"] for r in requests], ["gpt-demo-fast", "gpt-demo-review"])

    def test_rejected_model_paste_cannot_apply_a_previous_selection(self):
        with self.chat() as requests:
            self.keys("C-k")
            self.expect("gpt-demo-review")
            self.keys("Down")
            self.tmux("set-buffer", "bad\nfilter")
            self.tmux("paste-buffer", "-p")
            self.keys("Enter")
            self.expect("Single line", "Ctrl+U")
            self.keys("C-u", "Enter")
            self.expect("Ask Lumen", "gpt-demo-fast")
            self.assertFalse(requests)

    def test_edit_through_a_model_switch(self):
        with self.chat(answer("DONE")) as requests:
            self.keys("replace", "C-u", "some wrd", "Left", "Left", "C-k")
            self.expect("gpt-demo-review")
            self.keys("Down", "Enter", "o", "Enter")
            self.expect("DONE")
            self.assertEqual([r["model"] for r in requests], ["gpt-demo-review"])
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], "some word")

    def test_filter_while_waiting_for_models(self):
        release = Event()

        def hold(stream):
            stream.write(delta("WORKING"))
            release.wait(5)
            stream.write(answer(" FINISHED", prefix="WORKING"))

        with self.chat(hold, answer("SECOND_DONE")) as requests:
            self.keys("first", "Enter")
            self.expect("WORKING")
            try:
                self.keys("C-k", "review")
                frame = self.expect("Loading models after this reply", "review▏")
                self.assertNotIn("F5 retry", frame)
            finally:
                release.set()
            self.expect("gpt-demo-review", "review▏")
            self.keys("Enter", "second", "Enter")
            self.expect("SECOND_DONE")
            self.assertEqual([r["model"] for r in requests], ["gpt-demo-fast", "gpt-demo-review"])
            self.assertIn("WORKING FINISHED", str(requests[1]["input"]))

    def test_theme_preview_cancel_and_apply(self):
        with self.chat(width=40, height=13) as requests:
            self.expect("LUMEN")
            self.keys("/theme", "Enter", "F2")
            self.expect("← Bare →")
            self.keys("Escape")
            self.expect("LUMEN", "Ask Lumen")
            self.keys("/theme", "Enter", "Right")
            self.expect("← Bare →", "Apply", "Cancel")
            self.keys("Escape")
            self.expect("LUMEN", "Ask Lumen")
            self.keys("Enter", "/theme", "Enter", "Left", "Enter")
            self.expect("✳ Lumen", "Ask Lumen")
            self.assertFalse(requests)

    def test_quit_saves_only_the_applied_theme(self):
        with self.chat(check_exit=True) as requests:
            self.expect("LUMEN")
            self.keys("/theme", "Enter", "Left", "Enter")
            self.expect("✳ Lumen", "Ask Lumen")
            self.keys("/theme", "Enter", "Right")
            self.expect("← Studio →")
            self.keys("Escape")
            self.expect("✳ Lumen", "Ask Lumen")
            self.keys("/quit", "Enter")
            self.expect("Exited with 0", "Terminal restored")
            self.assertEqual((self.home / "lumen-tui-preview/layout").read_text().strip(), "Paper")
            self.assertFalse(requests)

    def test_local_commands_never_become_prompts(self):
        with self.chat(answer("DONE")) as requests:
            self.keys("/help", "Enter")
            self.expect("Keyboard shortcuts")
            self.keys("Escape")
            self.expect("Ask Lumen")
            self.keys("/pane", "Enter")
            self.expect("No pane")
            self.keys("C-u", "/tmp/code", "Enter")
            self.expect("DONE")
            self.assertEqual(len(requests), 1)
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], "/tmp/code")

    def test_help_and_resize_preserve_input(self):
        for theme, title in [("Bare", "lm "), ("Paper", "✳ Lumen"), ("Dusk", "✳ lumen"), ("Studio", "◈ LUMEN")]:
            with self.subTest(theme=theme), self.chat(theme=theme) as requests:
                self.expect(title)
                self.keys("unsent", "F1")
                self.expect("Keyboard shortcuts")
                self.tmux("resize-window", "-x", "40", "-y", "13")
                self.expect("Keyboard shortcuts", "Esc close", "Erase word / draft")
                self.keys("Escape")
                self.expect("unsent▏")
                self.assertFalse(requests)

    def test_complete_pasted_commands_accept_terminal_line_endings(self):
        with self.chat(answer("DONE"), width=40, height=13) as requests:
            for command, marker in [("/help\n", "Keyboard shortcuts"),
                                    ("/theme\r\n", "Enter Apply"),
                                    ("/pane\r", "No pane yet")]:
                self.tmux("set-buffer", command)
                self.tmux("paste-buffer", "-p", "-r")
                self.keys("Enter")
                self.expect(marker)
                self.keys("Escape")
                self.expect("Ask Lumen", "Enter send")
            self.assertFalse(requests)
            self.tmux("set-buffer", "/q\n")
            self.tmux("paste-buffer", "-p", "-r")
            self.keys("Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], "/q\n")

    def test_pasted_line_endings_are_visible_and_sent_unchanged(self):
        mixed = "\r\none\r\ntwo\nthree\rfour\r\n"
        for text, flags, expected in [
            ("one\ntwo\nthree\nfour", [], "one\rtwo\rthree\rfour"),
            (mixed, ["-r"], mixed),
        ]:
            with self.subTest(flags=flags), self.chat(answer("DONE"), width=52) as requests:
                self.tmux("set-buffer", text)
                self.tmux("paste-buffer", "-p", *flags)
                self.expect("one↵two↵three↵four")
                self.keys("Enter")
                frame = self.expect("DONE")
                self.assertIn("› one\n    two\n    three\n    four", frame)
                self.assertEqual(requests[0]["input"][-1]["content"][0]["text"], expected)

    def test_cursor_crosses_crlf_as_one_symbol_in_a_clipped_draft(self):
        with self.chat(answer("DONE"), width=40, height=13) as requests:
            text = "界" * 30 + "\r\n\tABC" + "界" * 30
            self.tmux("set-buffer", text)
            self.tmux("paste-buffer", "-p", "-r")
            self.keys("C-a", *(["Right"] * 30))
            frame = self.expect("▏↵→ABC")
            self.assertEqual(frame.count("…"), 2)
            self.keys("Right")
            self.expect("↵▏→ABC")
            self.keys("Right", "BSpace", "Left", "!", "Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"],
                             text.replace("\r\n\t", "!\r\n"))

    def test_paste_and_edit_unicode(self):
        with self.chat(answer("DONE"), width=40) as requests:
            text = "an example " * 6 + "👩🏽‍💻e\u0301界"
            self.tmux("set-buffer", text)
            self.tmux("paste-buffer", "-p")
            self.keys("Left", "BSpace", "Left", "DC", "C-a", "start ", "C-e", "!", "Enter")
            self.expect("DONE")
            self.assertEqual(requests[0]["input"][-1]["content"][0]["text"],
                             "start " + "an example " * 6 + "界!")

    def test_cancel_while_editing(self):
        release = Event()

        def hold(stream):
            stream.write(delta("IN_PROGRESS"))
            release.wait(5)

        with self.chat(hold, answer("SECOND_DONE")) as requests:
            self.keys("first", "Enter")
            self.expect("IN_PROGRESS")
            try:
                self.keys("new drft", "Left", "Left", "Escape")
                frame = self.expect("Stopped", "new dr▏ft")
                self.assertNotIn("file operation", frame)
            finally:
                release.set()
            self.keys("a", "Enter")
            self.expect("SECOND_DONE")
            self.assertEqual(requests[1]["input"][-1]["content"][0]["text"], "new draft")

    def test_escape_closes_overlay_before_stopping_the_reply(self):
        release = Event()

        def hold(stream):
            stream.write(delta("REPLY"))
            release.wait(5)
            stream.write(answer(" FINISHED", prefix="REPLY"))

        panel = tool("panel", id="task", title="Tasks", rows=[dict(kind="text", text="Look up")])
        with self.chat(panel, hold, answer("FOLLOW_UP"), width=40, height=13):
            try:
                self.keys("run", "Enter")
                self.expect("REPLY", "F3 pane")
                self.keys("draft", "F3")
                frame = self.expect("Look up", "Esc hide pane", "draft▏")
                self.assertNotIn("http:", frame)
                self.keys("Escape")
                self.expect("REPLY", "F3 pane", "draft▏")
            finally:
                release.set()
            self.expect("REPLY FINISHED", "draft▏")
            self.keys("F3")
            self.expect("Look up", "draft▏")
            self.keys("Enter")
            self.expect("FOLLOW_UP", "F3 pane")

    def test_history_navigation_preserves_a_draft_and_its_cursor(self):
        history = "\n".join(f"Row {i:03}" for i in range(28))
        with self.chat(answer(history), answer("DONE"), width=41, height=13) as requests:
            self.keys("run", "Enter")
            self.expect("Row 027")
            self.keys("Home", "draft", "Home")
            self.expect("Row 000", "draft▏", "End to follow")
            self.keys("C-a", "my ", "End")
            self.expect("Row 027", "my ▏draft")
            self.keys("Enter")
            self.expect("DONE")
            self.assertEqual(requests[1]["input"][-1]["content"][0]["text"], "my draft")

    def test_pane_arrives_after_requesting_it(self):
        release = Event()

        def delayed(stream):
            release.wait(5)
            stream.write(tool("panel", id="task", title="Plan", rows=[dict(kind="text", text="Review")]))

        with self.chat(delayed, answer("FINISHED"), width=52):
            self.keys("F3")
            self.expect("No pane yet")
            self.keys("Escape", "go", "Enter")
            try:
                self.expect("Working")
                self.keys("/pane", "Enter")
                self.expect("No pane yet")
            finally:
                release.set()
            frame = self.expect("FINISHED", "F3 pane")
            self.assertNotIn("No pane yet", frame)
            self.keys("F3")
            self.expect("Review", "Esc hide pane")
            self.keys("Escape")
            self.expect("FINISHED", "F3 pane")

    def test_paging_an_overlay_leaves_chat_in_place(self):
        tasks = [dict(kind="text", text=f"Task {i:02}") for i in range(24)]
        panel = tool("panel", id="demo", title="Roadmap", rows=tasks)
        history = "".join(f"Line {i:02}\n" for i in range(50)) + "END OF REPORT"
        with self.chat(panel, answer(history), width=80, height=17):
            self.keys("go", "Enter")
            self.expect("END OF REPORT", "Ask Lumen")
            self.keys("F3", "NPage")
            self.expect("Task 06", "Task 12", "PgUp pane")
            self.keys("PPage")
            self.expect("Roadmap", "Task 00")
            self.keys("End")
            self.expect("Task 23")
            self.keys("F3")
            self.expect("END OF REPORT", "PgUp history")
            self.keys("F3")
            self.expect("Task 23")
            self.keys("Home")
            self.expect("Roadmap")
            self.tmux("resize-window", "-x", "96")
            self.expect("Roadmap", "END OF REPORT")
            self.keys("F3")
            self.expect("F3 pane")
            self.tmux("resize-window", "-x", "52")
            self.expect("END OF REPORT", "F3 pane", "Enter send")
            self.keys("Home")
            self.expect("Line 00", "History")
            self.keys("F3", "End", "Escape")
            self.expect("Line 00", "History")

    def test_side_pane_and_scrollback(self):
        panel = tool("panel", id="task", title="Plan", rows=[dict(kind="text", text="Review")])
        history = "\n".join(f"Row {i:03}" for i in range(150))
        with self.chat(panel, answer(history)) as requests:
            self.keys("run", "Enter")
            self.expect("Row 149", "Plan")
            self.keys("Home")
            self.expect("Row 000")
            self.tmux("resize-window", "-x", "62", "-y", "15")
            self.expect("F3 pane", "Row 000")
            self.keys("F3")
            self.expect("Review")
            self.keys("F3", "End")
            self.expect("Row 149")
            self.assertEqual(len(requests), 2)


if __name__ == "__main__":
    unittest.main()
