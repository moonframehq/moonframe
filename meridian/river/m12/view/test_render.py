"""Synthetic protocol and editor tests. No GTK, guest or user data."""

import json
import signal
import subprocess
import unittest
from unittest.mock import MagicMock, Mock, call, patch

import render


def entry(target="field", value="", focus=True, **changes):
    node = dict(
        kind="input", style="", target=target, value=value,
        placeholder="Amount", disabled=False, focus=focus,
    )
    node.update(changes)
    return node


def button(target="action", **changes):
    node = dict(
        kind="button", style="primary", target=target,
        label="Apply", disabled=False,
    )
    node.update(changes)
    return node


def wire(revision=0, children=None, **changes):
    data = dict(
        revision=revision, title="Example",
        children=[entry(), button()] if children is None else children,
        error="",
    )
    data.update(changes)
    return json.dumps(data, ensure_ascii=False).encode() + b"\n"


def loaded(children=None):
    editor = render.Editor()
    editor.accept(render.Scene.decode(wire(children=children)))
    editor.focus(True, True, True)
    return editor


def ack(editor, children=None, error=""):
    before = editor.scene
    revision = before.revision + int(not error)
    if children is None:
        children = before.children
    return editor.accept(render.Scene.decode(
        wire(revision, children, error=error), before,
    ))


class SceneTests(unittest.TestCase):
    def test_all_nodes_and_styles(self):
        children = [
            dict(kind="text", style=style, text="Example")
            for style in sorted(render.STYLES)
        ]
        children.extend([
            dict(kind="divider", style=""),
            dict(kind="column", style="card", children=[
                dict(kind="row", style="", children=[entry(), button()]),
            ]),
        ])
        scene = render.Scene.decode(wire(children=children))
        self.assertEqual(set(scene.targets), {"field", "action"})
        self.assertEqual(scene.initial_focus(), "field")

    def test_focus_prefers_requested_entry_then_enabled_button(self):
        for children, expected in [
            ([button(), entry()], "field"),
            ([entry(focus=False), button()], "action"),
            ([entry(disabled=True), button()], "action"),
            ([button(disabled=True), button("other")], "other"),
            ([entry(focus=False)], "field"),
            ([], None),
        ]:
            with self.subTest(children=children):
                scene = render.Scene.decode(wire(children=children))
                self.assertEqual(scene.initial_focus(), expected)

    def test_bad_shapes_and_limits(self):
        invalid = [
            wire(1),
            wire(False),
            wire(error="startup rejection"),
            wire(title="bad\0title"),
            wire(children=[entry(), button("field")]),
            wire(children=[entry(value="é" * 129)]),
            wire(children=[entry(value="one\ntwo")]),
            wire(children=[entry(target="é" * 65)]),
            wire(children=[entry(focus=1)]),
            wire(children=[button(disabled=0)]),
            wire(children=[button(style="unknown")]),
            wire(children=[button(extra=True)]),
            wire(children=[dict(kind="image", style="")]),
            wire(children=[dict(kind="row", style="", children={})]),
            wire(children=[dict(kind="divider", style="")] * 129),
            wire().replace(b'"Example"', b'"Example","title":"Other"'),
            wire().replace(b'"Example"', b'"\xff"'),
            wire().replace(b'"Example"', b'"\\ud800"'),
        ]
        for packet in invalid:
            with self.subTest(packet=packet[:80]), self.assertRaises(ValueError):
                render.Scene.decode(packet)

    def test_exact_node_and_depth_bounds(self):
        divider = dict(kind="divider", style="")
        render.Scene.decode(wire(children=[divider] * 128))
        children = [divider]
        for _ in range(7):
            children = [dict(kind="column", style="", children=children)]
        render.Scene.decode(wire(children=children))
        children = [dict(kind="row", style="", children=children)]
        with self.assertRaises(ValueError):
            render.Scene.decode(wire(children=children))

    def test_revision_and_rejection(self):
        before = render.Scene.decode(wire())
        render.Scene.decode(wire(1), before)
        render.Scene.decode(wire(error="Try again"), before)
        for packet in [
            wire(0), wire(2), wire(1, error="No"),
            wire(error="No", title="Changed"),
            wire(children=[entry(value="changed")], error="No"),
        ]:
            with self.assertRaises(ValueError):
                render.Scene.decode(packet, before)


class EditorTests(unittest.TestCase):
    def test_ready_once_after_focus(self):
        editor = render.Editor()
        self.assertFalse(editor.focus(True, True, True))
        editor.accept(render.Scene.decode(wire()))
        for conditions in [
            (False, True, True), (True, False, True), (True, True, False),
        ]:
            self.assertFalse(editor.focus(*conditions))
            self.assertFalse(editor.click("action"))
        self.assertTrue(editor.focus(True, True, True))
        self.assertFalse(editor.focus(True, True, True))

    def test_rapid_edits_survive_older_acknowledgments(self):
        editor = loaded()
        self.assertTrue(editor.change("field", "1"))
        self.assertEqual(
            editor.next_packet(),
            b'{"revision":0,"target":"field","event":"change","value":"1"}\n',
        )
        editor.change("field", "12")
        editor.change("field", "123")
        self.assertIsNone(editor.next_packet())
        self.assertTrue(ack(editor, [entry(value="1"), button()]))
        self.assertEqual(editor.displayed_value("field"), "123")
        self.assertEqual(json.loads(editor.next_packet()), {
            "revision": 1, "target": "field", "event": "change", "value": "123",
        })
        ack(editor, [entry(value="123"), button()])
        self.assertIsNone(editor.next_packet())

    def test_click_is_an_ordering_boundary(self):
        editor = loaded()
        editor.change("field", "1")
        editor.next_packet()
        editor.change("field", "12")
        editor.click("action")
        editor.change("field", "123")

        ack(editor, [entry(value="1"), button()])
        self.assertEqual(json.loads(editor.next_packet())["value"], "12")
        ack(editor, [entry(value="12"), button()])
        self.assertEqual(json.loads(editor.next_packet()), {
            "revision": 2, "target": "action", "event": "click",
        })
        self.assertEqual(editor.displayed_value("field"), "123")
        ack(editor, [entry(value=""), button()])
        self.assertEqual(json.loads(editor.next_packet())["value"], "123")

    def test_stale_clicks_are_dropped(self):
        for replacement in [
            [], [button(disabled=True)], [button(label="Different")],
            [button(style="danger")], [entry("action")],
        ]:
            with self.subTest(replacement=replacement):
                editor = loaded()
                editor.change("field", "1")
                editor.next_packet()
                editor.click("action")
                ack(editor, replacement)
                self.assertIsNone(editor.next_packet())

    def test_disappearing_target_does_not_resurrect(self):
        editor = loaded()
        editor.change("field", "1")
        editor.next_packet()
        editor.change("field", "12")
        ack(editor, [button()])
        editor.click("action")
        editor.next_packet()
        ack(editor, [entry(), button()])
        self.assertEqual(editor.displayed_value("field"), "")
        self.assertIsNone(editor.next_packet())

    def test_rejection_preserves_newer_edit_and_cancels_click(self):
        editor = loaded()
        editor.change("field", "1")
        editor.next_packet()
        editor.click("action")
        editor.change("field", "12")
        self.assertFalse(ack(editor, error="Retry"))
        self.assertEqual(editor.displayed_value("field"), "12")
        self.assertEqual(json.loads(editor.next_packet())["revision"], 0)
        ack(editor, [entry(value="12"), button()])
        self.assertIsNone(editor.next_packet())

    def test_rejected_draft_can_be_corrected(self):
        editor = loaded()
        editor.change("field", "wrong")
        editor.next_packet()
        ack(editor, error="Invalid value")
        self.assertEqual(editor.displayed_value("field"), "wrong")
        self.assertFalse(editor.click("action"))
        self.assertTrue(editor.change("field", "42"))
        self.assertEqual(json.loads(editor.next_packet())["value"], "42")

    def test_byte_limit_and_opaque_target(self):
        target = 'é/\\"' * 20
        editor = loaded([entry(target), button()])
        self.assertTrue(editor.change(target, "é" * 128))
        packet = editor.next_packet()
        self.assertLessEqual(len(packet), render.REQUEST)
        self.assertEqual(json.loads(packet)["target"], target)
        self.assertFalse(editor.change(target, "é" * 129))
        ack(editor, [entry(target, "é" * 128), button()])
        self.assertEqual(editor.displayed_value(target), "é" * 129)
        self.assertFalse(editor.click("action"))
        self.assertIsNone(editor.next_packet())
        self.assertTrue(editor.change(target, ""))
        self.assertEqual(json.loads(editor.next_packet())["value"], "")

    def test_disabled_and_wrong_kind_actions(self):
        editor = loaded([entry(disabled=True), button(disabled=True)])
        self.assertFalse(editor.click("action"))
        self.assertFalse(editor.click("field"))
        self.assertFalse(editor.change("field", "a"))
        self.assertFalse(editor.change("action", "a"))
        self.assertFalse(editor.click("missing"))
        self.assertIsNone(editor.next_packet())

    def test_repeated_clicks_are_bounded(self):
        editor = loaded([button()])
        for _ in range(render.MAX_CLICKS):
            self.assertTrue(editor.click("action"))
        self.assertFalse(editor.click("action"))
        for revision in range(render.MAX_CLICKS):
            packet = json.loads(editor.next_packet())
            self.assertEqual(packet["revision"], revision)
            ack(editor)
        self.assertIsNone(editor.next_packet())


class NativeEditingTests(unittest.TestCase):
    def test_unchanged_entry_does_not_touch_selection(self):
        widget = Mock()
        widget.get_text.return_value = "123"
        render.update_entry(widget, "123")
        widget.set_text.assert_not_called()
        widget.set_position.assert_not_called()
        widget.select_region.assert_not_called()

    def test_controlled_correction_clamps_cursor(self):
        widget = Mock()
        widget.get_text.return_value = "1234"
        widget.get_position.return_value = 4
        widget.get_selection_bounds.return_value = ()
        render.update_entry(widget, "12")
        widget.set_text.assert_called_once_with("12")
        widget.set_position.assert_called_once_with(2)

    def test_reverse_selection_is_preserved(self):
        widget = Mock()
        widget.get_text.return_value = "1234"
        widget.get_position.return_value = 1
        widget.get_selection_bounds.return_value = (1, 4)
        render.update_entry(widget, "123")
        widget.select_region.assert_called_once_with(3, 1)


class WorkerTests(unittest.TestCase):
    def test_fragmented_reply_and_exact_bound(self):
        data = wire(children=[entry(value="été")]).rjust(render.REPLY)
        cut = data.index(b"\xc3") + 1
        with patch("render.select.select", return_value=([3], [], [])), \
                patch("render.os.read", side_effect=[data[:cut], data[cut:]]) as read:
            scene = render.read_scene(3, None)
            self.assertEqual(scene.targets["field"]["value"], "été")
            read.assert_called_with(3, render.REPLY - cut)

    def test_framing_errors(self):
        for parts, error in [
            ([b"x" * render.REPLY], ValueError),
            ([wire() + wire()], ValueError),
            ([wire()[:-1], b""], EOFError),
        ]:
            with patch("render.select.select", return_value=([3], [], [])), \
                    patch("render.os.read", side_effect=parts), \
                    self.assertRaises(error):
                render.read_scene(3, None)

    def test_timeout_close_and_partial_write(self):
        channel = Mock()
        with patch("render.select.select", return_value=([channel], [], [])), \
                self.assertRaises(ConnectionAbortedError):
            render.read_scene(3, None, channel)
        with patch("render.select.select", return_value=([], [], [])), \
                self.assertRaises(TimeoutError):
            render.read_scene(3, None)
        with patch("render.select.select", return_value=([], [4], [])), \
                patch("render.os.write", return_value=1), \
                self.assertRaises(ConnectionError):
            render.write_packet(4, render.READY)

    def test_markers_are_separate_from_worker_packets(self):
        child, channel, deliver = Mock(), Mock(), Mock()
        child.stdout.fileno.return_value = 3
        child.stdin.fileno.return_value = 4
        request = render.Action("action", "click").encode(0)
        channel.recv.side_effect = [
            render.READY, request, request, render.UPDATED, b"",
        ]
        responses = [wire(), wire(error="Retry"), wire(1)]
        reply = ([3], [], [])
        command = ([channel], [], [])
        events = [reply, command, command, reply, command, reply, command, command]
        with patch("render.os.set_blocking"), \
                patch("render.write_packet") as write, \
                patch("render.os.read", side_effect=responses), \
                patch("render.select.select", side_effect=events):
            render.exchange(channel, child, deliver)

        self.assertEqual(write.call_args_list, [
            call(1, b"READY\n"), call(4, request), call(4, request),
            call(1, b"UPDATED\n"),
        ])
        self.assertEqual(deliver.call_count, 3)

    def test_idle_worker_disconnect(self):
        child, channel = Mock(), Mock()
        child.stdout.fileno.return_value = 3
        child.stdin.fileno.return_value = 4
        with patch("render.os.set_blocking"), \
                patch("render.os.read", return_value=wire()), \
                patch("render.select.select", return_value=([3], [], [])), \
                self.assertRaises(ConnectionError):
            render.exchange(channel, child, Mock())

    def test_failure_closes_pipes_and_reaps(self):
        child = Mock()
        timeout = subprocess.TimeoutExpired("worker", 0.5)
        child.wait.side_effect = [timeout, timeout, 0]
        deliver = Mock()
        with patch("render.spawn", return_value=child), \
                patch("render.os.set_blocking"), \
                patch("render.exchange", side_effect=EOFError):
            render.run_worker(MagicMock(), "example", deliver)
        child.stdin.close.assert_called_once()
        child.stdout.close.assert_called_once()
        child.terminate.assert_called_once()
        child.kill.assert_called_once()
        self.assertEqual(child.wait.call_count, 3)
        deliver.assert_called_once_with(None)

    def test_parent_death_guard_before_exec(self):
        with patch("ctypes.CDLL") as libc, \
                patch("render.os.getppid", return_value=1), \
                patch("render.os.execl") as execute:
            libc.return_value.prctl.return_value = 0
            with self.assertRaises(SystemExit):
                render.launch_worker(999, "example")
            libc.return_value.prctl.assert_called_once_with(
                1, signal.SIGKILL, 0, 0, 0,
            )
            execute.assert_not_called()


if __name__ == "__main__":
    unittest.main()
