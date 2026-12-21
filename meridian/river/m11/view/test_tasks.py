"""No GTK, display, subprocess, or user storage required."""

import json
import signal
import subprocess
import unittest
from unittest.mock import MagicMock, Mock, call, patch

import tasks


def wire(revision=0, labels=(), **changes):
    rows = [dict(label=text, done=done, action=f"toggle:{i}")
            for i, (text, done) in enumerate(labels, 1)]
    done = sum(row["done"] for row in rows)
    data = dict(revision=revision, title="Tasks", summary=f"{done} of {len(rows)} complete",
                rows=rows, add=len(rows) < 24, clear=bool(done), error="")
    data.update(changes)
    return json.dumps(data, ensure_ascii=False).encode() + b"\n"


OPEN = [("morning tide", False)]
DONE = [("morning tide", True)]


def loaded(labels=()):
    editor = tasks.Editor()
    editor.accept(tasks.View.decode(wire(labels=labels), None))
    editor.focus(True, True, True)
    return editor


class EditorTests(unittest.TestCase):
    def test_ready_once_when_loaded_mapped_active_and_focused(self):
        editor = tasks.Editor()
        self.assertFalse(editor.focus(True, True, True))
        editor.accept(tasks.View.decode(wire(labels=DONE), None))
        for conditions in [(False, True, True), (True, False, True), (True, True, False)]:
            self.assertFalse(editor.focus(*conditions))
            self.assertIsNone(editor.begin("toggle:1"))
        self.assertTrue(editor.focus(True, True, True))
        self.assertFalse(editor.focus(True, True, True))

    def test_one_request_until_ack_preserves_new_input(self):
        editor = loaded()
        self.assertEqual(editor.begin("add", "morning tide"),
                         b'{"revision":0,"action":"add","text":"morning tide"}\n')
        editor.edits += 1
        self.assertIsNone(editor.begin("add", "next"))
        self.assertFalse(editor.accept(tasks.View.decode(wire(1, OPEN), editor.view)))
        self.assertEqual(editor.begin("toggle:1", "next"), b'{"revision":1,"action":"toggle:1"}\n')
        self.assertIsNone(editor.begin("toggle:1"))
        self.assertFalse(editor.accept(tasks.View.decode(wire(2, DONE), editor.view)))
        self.assertEqual(editor.begin("clear"), b'{"revision":2,"action":"clear"}\n')
        self.assertFalse(editor.accept(tasks.View.decode(wire(3), editor.view)))

    def test_only_successful_unchanged_add_clears_entry(self):
        editor = loaded()
        request = editor.begin("add", "morning tide")
        self.assertFalse(editor.accept(tasks.View.decode(wire(error="Retry"), editor.view)))
        self.assertEqual(editor.begin("add", "morning tide"), request)
        self.assertTrue(editor.accept(tasks.View.decode(wire(1, OPEN), editor.view)))

    def test_limits_and_rendered_actions(self):
        editor = loaded()
        for text in ("", "  ", "a\nb", "a\r", "\0", "é" * 61, "a" * 121):
            with self.subTest(text=text), self.assertRaises(ValueError):
                editor.begin("add", text)
        packet = editor.begin("add", "é" * 60)
        self.assertLessEqual(len(packet), 1024)
        self.assertEqual(json.loads(packet)["text"], "é" * 60)
        editor = loaded(OPEN * 24)
        for action in ("add", "toggle:0", "toggle:25", "clear", "delete"):
            self.assertIsNone(editor.begin(action, "task"))
        self.assertIsNotNone(editor.begin("toggle:24"))
        with self.assertRaises(ValueError):
            tasks.View.decode(wire(labels=OPEN * 25), None)
        editor = loaded(DONE)
        editor.accept(tasks.View.decode(wire(labels=DONE, add=False, clear=False), None))
        self.assertIsNone(editor.begin("add", "more"))
        self.assertIsNone(editor.begin("clear"))

    def test_saved_follows_entry_and_controls_update(self):
        window = tasks.Tasks.__new__(tasks.Tasks)
        window.closed = window.closing = False
        window.editor = loaded()
        window.rows = []
        window.entry, window.title, window.summary = Mock(), Mock(), Mock()
        window.progress, window.paper, window.status_text = Mock(), Mock(), Mock()
        window.controls, window.send = Mock(), Mock()
        window.editor.begin("add", "morning tide")
        window.receive(tasks.View.decode(wire(error="retry"), window.editor.view))
        window.send.assert_not_called()
        window.entry.set_text.assert_not_called()
        window.controls.reset_mock()
        window.editor.begin("add", "morning tide")
        view = tasks.View.decode(wire(1, OPEN), window.editor.view)

        def on_marker(packet):
            self.assertEqual(packet, tasks.SAVED)
            self.assertIs(window.editor.view, view)
            window.entry.set_text.assert_called_once_with("")
            window.controls.assert_called_once_with()
            self.assertEqual(window.editor.begin("toggle:1"),
                             b'{"revision":1,"action":"toggle:1"}\n')

        window.send.side_effect = on_marker
        window.listing = Mock()
        with patch("tasks.TaskRow"):
            window.receive(view)
        window.send.assert_called_once_with(tasks.SAVED)

    def test_escape_during_save_defers_destroy_until_marker(self):
        window = tasks.Tasks.__new__(tasks.Tasks)
        window.closed = window.closing = False
        window.editor = loaded(DONE)
        window.editor.begin("clear")
        window.rows = [Mock()]
        window.entry, window.title, window.summary = Mock(), Mock(), Mock()
        window.progress, window.paper, window.status_text = Mock(), Mock(), Mock()
        window.controls = Mock()
        events = Mock()
        window.window, window.send = events.window, events.send
        self.assertTrue(window.close())
        events.window.destroy.assert_not_called()
        window.receive(tasks.View.decode(wire(1), window.editor.view))
        self.assertEqual(events.mock_calls, [call.send(tasks.SAVED), call.window.destroy()])

    def test_ctrl_d_uses_first_rendered_action_even_outside_entry(self):
        window = tasks.Tasks.__new__(tasks.Tasks)
        window.editor = loaded(DONE + OPEN)
        window.submit = Mock()
        event = Mock(state=4, keyval=68)
        with patch.object(tasks, "Gdk", create=True) as gdk:
            gdk.ModifierType.CONTROL_MASK = 4
            gdk.KEY_d = gdk.keyval_to_lower.return_value = 100
            self.assertTrue(window.key(None, event))
            window.submit.assert_called_once_with("toggle:1")
            window.window = Mock()
            event.keyval = gdk.KEY_Escape
            self.assertTrue(window.key(None, event))
            window.window.destroy.assert_called_once_with()


class WorkerTests(unittest.TestCase):
    def test_bad_views_and_false_acks(self):
        before = tasks.View.decode(wire(labels=OPEN), None)
        for packet in (wire(1), wire(False), wire(add=1), wire(summary="bad\0text"),
                       wire(labels=[("a", 1)]), wire(labels=[("é" * 61, False)]),
                       wire(labels=OPEN).replace(b"toggle:1", b"toggle:2"),
                       wire().replace(b'"Tasks"', b'"Tasks","title":"Tasks"'),
                       wire().replace(b'"Tasks"', b'"\xff"'),
                       wire().replace(b"complete", b"\\ud800")):
            with self.subTest(packet=packet), self.assertRaises(ValueError):
                tasks.View.decode(packet, None)
        for packet in (wire(0, DONE), wire(2, DONE), wire(1, OPEN, error="failed"),
                       wire(0, DONE, error="failed")):
            with self.assertRaises(ValueError):
                tasks.View.decode(packet, before)

    def test_fragmented_exact_bound_and_bad_framing(self):
        data = wire(labels=[("été", True)])
        data = data.rjust(32768)
        cut = data.index(b"\xc3") + 1
        with patch("tasks.select.select", return_value=([3], [], [])), \
                patch("tasks.os.read", side_effect=[data[:cut], data[cut:]]) as read:
            self.assertEqual(tasks.read_view(3, None).rows[0].label, "été")
            read.assert_called_with(3, 32768 - cut)
        for parts, error in (([b"x" * 32768], ValueError), ([wire() + wire()], ValueError),
                             ([wire()[:-1], b""], EOFError)):
            with patch("tasks.select.select", return_value=([3], [], [])), \
                    patch("tasks.os.read", side_effect=parts), self.assertRaises(error):
                tasks.read_view(3, None)

    def test_startup_close_timeout_and_partial_write(self):
        channel = Mock()
        with patch("tasks.select.select", return_value=([channel], [], [])), \
                self.assertRaises(ConnectionAbortedError):
            tasks.read_view(3, None, channel)
        with patch("tasks.select.select", return_value=([], [], [])), self.assertRaises(TimeoutError):
            tasks.read_view(3, None)
        with patch("tasks.select.select", return_value=([], [4], [])), \
                patch("tasks.os.write", return_value=1) as write, self.assertRaises(ConnectionError):
            tasks.write_packet(4, tasks.READY)
        write.assert_called_once()

    def test_markers_are_separate_from_worker_data(self):
        child, channel, deliver = Mock(), Mock(), Mock()
        child.stdout.fileno.return_value = 3
        child.stdin.fileno.return_value = 4
        request = loaded(DONE).begin("toggle:1")
        channel.recv.side_effect = [tasks.READY, request, request, tasks.SAVED, b""]
        responses = [wire(labels=DONE), wire(labels=DONE, error="retry"), wire(1, OPEN)]
        reply = ([3], [], [])
        command = ([channel], [], [])
        events = [reply, command, command, reply, command, reply, command, command]
        with patch("tasks.os.set_blocking"), patch("tasks.write_packet") as write, \
                patch("tasks.os.read", side_effect=responses), \
                patch("tasks.select.select", side_effect=events):
            def before_gtk_accepts(view):
                self.assertNotIn(call(1, tasks.SAVED), write.call_args_list)

            deliver.side_effect = before_gtk_accepts
            tasks.exchange(channel, child, deliver)
        self.assertEqual(write.call_args_list, [
            call(1, b"RESTORED\n"), call(1, b"READY\n"),
            call(4, request), call(4, request), call(1, b"SAVED\n"),
        ])
        self.assertEqual(deliver.call_count, 3)

    def test_failure_still_closes_and_reaps(self):
        child = Mock()
        timeout = subprocess.TimeoutExpired("worker", .5)
        child.wait.side_effect = [timeout, timeout, 0]
        deliver = Mock()
        with patch("tasks.spawn", return_value=child), patch("tasks.os.set_blocking"), \
                patch("tasks.exchange", side_effect=EOFError):
            tasks.run_worker(MagicMock(), deliver)
        child.stdin.close.assert_called_once()
        child.stdout.close.assert_called_once()
        child.terminate.assert_called_once()
        child.kill.assert_called_once()
        self.assertEqual(child.wait.call_count, 3)
        deliver.assert_called_once_with(None)

    def test_parent_death_race_before_exec(self):
        with patch("ctypes.CDLL") as libc, patch("tasks.os.getppid", return_value=1), \
                patch("tasks.os.execl") as execute:
            libc.return_value.prctl.return_value = 0
            with self.assertRaises(SystemExit):
                tasks.launch_worker(123)
            libc.return_value.prctl.assert_called_once_with(1, signal.SIGKILL, 0, 0, 0)
            execute.assert_not_called()


class WindowFailureTests(unittest.TestCase):
    def window(self):
        window = tasks.Tasks.__new__(tasks.Tasks)
        window.editor = tasks.Editor()
        window.closed = window.closing = False
        window.rows = []
        for name in ("window", "controls", "listing", "status_text", "entry", "paper",
                     "title", "summary", "progress", "send", "hint", "check_ready"):
            setattr(window, name, Mock())
        return window

    def test_failed_save_cancels_close_and_keeps_draft(self):
        window = self.window()
        window.editor = loaded()
        window.editor.begin("add", "keep this")
        window.close()
        self.assertTrue(window.closing)
        window.receive(tasks.View.decode(wire(error="Cannot save"), window.editor.view))
        window.window.destroy.assert_not_called()
        window.entry.set_text.assert_not_called()
        window.entry.set_editable.assert_called_with(True)
        window.send.assert_not_called()
        self.assertFalse(window.closing)

    def test_worker_loss_does_not_block_launch_queue(self):
        window = self.window()
        window.receive(None)
        window.window.destroy.assert_called_once()

    def test_storage_failure_keeps_window_read_only(self):
        window = self.window()
        window.receive(tasks.View.decode(wire(error="Damaged"), None))
        window.entry.set_editable.assert_called_with(False)
        window.paper.set_visible_child_name.assert_called_with("unavailable")
        window.summary.set_text.assert_called_with("")
        window.hint.set_text.assert_called_with("Esc  Close")
        window.check_ready.assert_called_once()
        self.assertFalse(window.editor.allows("add"))


if __name__ == "__main__":
    unittest.main()
