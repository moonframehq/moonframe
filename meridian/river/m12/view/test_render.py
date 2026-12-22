"""Synthetic protocol and editor tests. No GTK, guest or user data."""

import json
import signal
import subprocess
import sys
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
    def test_divider_is_passive_between_controls(self):
        scene = render.Scene.decode(wire(children=[
            button(), dict(kind="divider", style=""), checkbox(),
        ]))
        self.assertEqual(list(scene.targets), ["action", "row-1"])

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

    def test_only_an_already_queued_run_shares_a_commit(self):
        editor = loaded([button(repeatable=True), button("other")])
        editor.click("action")
        self.assertEqual(json.loads(editor.next_packet()), {
            "event": "click", "target": "action", "revision": 0,
        })
        for target in ("action", "action", "other", "action"):
            self.assertTrue(editor.click(target))
        self.assertIsNone(editor.next_packet())
        ack(editor)
        self.assertEqual(json.loads(editor.next_packet()), {
            "event": "click", "target": "action", "revision": 1, "repeat": 2,
        })
        ack(editor)
        self.assertEqual(json.loads(editor.next_packet())["target"], "other")
        ack(editor)
        self.assertNotIn("repeat", json.loads(editor.next_packet()))
        ack(editor)
        self.assertFalse(editor.busy)

    def test_repeat_requires_fresh_capability(self):
        editor = loaded([button(repeatable=True)])
        editor.click("action")
        editor.next_packet()
        editor.click("action")
        editor.click("action")
        ack(editor, [button()])
        self.assertNotIn("repeat", json.loads(editor.next_packet()))
        ack(editor, [button(disabled=True)])
        self.assertFalse(editor.busy)
        for invalid in (button(repeatable=1), button(repeatable=False),
                        entry(repeatable=True), checkbox(repeatable=True)):
            with self.assertRaises(ValueError):
                render.Scene.decode(wire(children=[invalid]))

    def test_rejected_burst_is_not_replayed(self):
        editor = loaded([button(repeatable=True), button("later")])
        for _ in range(render.MAX_CLICKS):
            self.assertTrue(editor.click("action"))
        self.assertFalse(editor.click("action"))
        self.assertEqual(json.loads(editor.next_packet())["repeat"], render.MAX_CLICKS)
        self.assertTrue(editor.click("later"))
        ack(editor, error="Save failed")
        self.assertEqual(editor.warning, "Save failed")
        self.assertIsNone(editor.next_packet())
        self.assertFalse(editor.busy)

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


def checkbox(target="row-1", **changes):
    node = dict(
        kind="checkbox", style="", target=target, label="Milk",
        checked=False, disabled=False,
    )
    node.update(changes)
    return node


def task(value="", **changes):
    return entry(value=value, submit=True, **changes)


class DurableSceneTests(unittest.TestCase):
    def test_strict_controls(self):
        for node in [
            checkbox(checked=1), checkbox(disabled="false"),
            checkbox(label=None), checkbox(style="primary"),
            checkbox(target=""), checkbox(action="toggle:1"),
            checkbox(submit=True), entry(submit=1), entry(submit=False),
            button(submit=True),
        ]:
            with self.subTest(node=node), self.assertRaises(ValueError):
                render.Scene.decode(wire(children=[node]))
        with self.assertRaises(ValueError):
            render.Scene.decode(wire(children=[checkbox(), checkbox()]))

    def test_persistence_state_is_scoped_to_reply(self):
        before = render.Scene.decode(wire(state="restored"))
        saved = render.Scene.decode(wire(1, state="saved"), before)
        self.assertEqual(render.Scene.decode(wire(2), saved).state, "")
        for state in ("", "saved", None, True, "unknown"):
            with self.assertRaises(ValueError):
                render.Scene.decode(wire(state=state))
        for packet in [
            wire(1, state="restored"), wire(1, state="unavailable"),
            wire(error="No", state="saved"), wire(1, state=None),
        ]:
            with self.assertRaises(ValueError):
                render.Scene.decode(packet, before)

    def test_read_only_with_enabled_nodes(self):
        editor = render.Editor()
        editor.accept(render.Scene.decode(wire(
            children=[task("Draft"), button(), checkbox()], state="unavailable",
        )))
        self.assertTrue(editor.focus(True, True, True))
        self.assertIsNone(editor.scene.initial_focus())
        self.assertIsNone(editor.first_checkbox())
        self.assertFalse(editor.submit("field"))
        self.assertFalse(editor.change("field", "edit"))
        self.assertFalse(editor.click("action"))
        self.assertFalse(editor.click("row-1"))
        self.assertFalse(editor.busy)

    def test_duplicate_labels_follow_stable_target_through_removal(self):
        editor = loaded([checkbox(disabled=True), checkbox("b"), checkbox("c")])
        self.assertEqual(editor.first_checkbox(), "b")
        editor.click("b")
        editor.next_packet()
        editor.click("b")
        editor.click("c")
        ack(editor, [checkbox("c"), checkbox("d")])
        self.assertEqual(editor.first_checkbox(), "c")
        self.assertEqual(json.loads(editor.next_packet()), {
            "revision": 1, "target": "c", "event": "click",
        })
        ack(editor, [checkbox("c", checked=True)])
        self.assertFalse(editor.busy)

    def test_submit_snapshots_are_ordered_and_never_sent_as_values(self):
        editor = loaded([task()])
        editor.change("field", "M")
        editor.next_packet()
        editor.change("field", "Mi")
        editor.change("field", "Milk")
        self.assertTrue(editor.submit("field"))
        self.assertEqual(editor.displayed_value("field"), "")
        self.assertFalse(editor.submit("field"))
        editor.change("field", "Tea")
        self.assertTrue(editor.submit("field"))
        editor.change("field", "Coffee")

        ack(editor, [task("M")])
        for value in ("Milk", "Tea"):
            self.assertEqual(json.loads(editor.next_packet())["value"], value)
            ack(editor, [task(value)])
            self.assertEqual(json.loads(editor.next_packet()), {
                "target": "field", "event": "submit",
                "revision": editor.scene.revision,
            })
            self.assertEqual(editor.displayed_value("field"), "Coffee")
            ack(editor, [task()])
        self.assertEqual(json.loads(editor.next_packet())["value"], "Coffee")
        ack(editor, [task("Coffee")])
        self.assertFalse(editor.busy)

    def test_last_slot_pauses_newer_edit_until_clear(self):
        editor = loaded([task("Last"), button()])
        editor.submit("field")
        editor.next_packet()
        editor.change("field", "N")
        editor.change("field", "Next")
        editor.click("action")
        ack(editor, [task(disabled=True), button()])
        self.assertEqual(editor.displayed_value("field"), "Next")
        self.assertFalse(editor.submit("field"))
        self.assertEqual(json.loads(editor.next_packet())["event"], "click")
        ack(editor, [task(), button()])
        self.assertEqual(json.loads(editor.next_packet()), {
            "event": "change", "target": "field", "value": "Next", "revision": 2,
        })
        ack(editor, [task("Next"), button()])
        self.assertTrue(editor.submit("field"))

    def test_paused_invalid_paste_allows_clear_but_never_sends(self):
        editor = loaded([task("Last"), button()])
        editor.submit("field")
        editor.next_packet()
        draft = "é" * 150
        self.assertFalse(editor.change("field", draft))
        ack(editor, [task(disabled=True), button()])
        self.assertEqual(editor.displayed_value("field"), draft)
        self.assertTrue(editor.click("action"))
        editor.next_packet()
        ack(editor, [task(), button()])
        self.assertEqual(editor.displayed_value("field"), draft)
        self.assertIsNone(editor.next_packet())
        self.assertFalse(editor.submit("field"))

    def test_removed_input_forgets_paused_text(self):
        editor = loaded([task("Last"), button()])
        editor.submit("field")
        editor.next_packet()
        editor.change("field", "Next")
        ack(editor, [task(disabled=True), button()])
        self.assertIsNone(editor.next_packet())
        for children in ([button()], [task(), button()]):
            editor.click("action")
            editor.next_packet()
            ack(editor, children)
        self.assertEqual(editor.displayed_value("field"), "")
        self.assertIsNone(editor.next_packet())

    def test_invalid_later_paste_preserves_preceding_batch(self):
        editor = loaded([task()])
        editor.change("field", "Tea")
        editor.submit("field")
        self.assertFalse(editor.change("field", "é" * 150))
        self.assertFalse(editor.submit("field"))
        self.assertEqual(json.loads(editor.next_packet())["value"], "Tea")
        ack(editor, [task("Tea")])
        self.assertEqual(json.loads(editor.next_packet())["event"], "submit")
        ack(editor, [task()])
        self.assertEqual(editor.displayed_value("field"), "é" * 150)
        self.assertFalse(editor.busy)

    def test_submit_requires_current_capability_and_exact_snapshot(self):
        for node in [task(disabled=True), entry(value="x"), checkbox("field")]:
            self.assertFalse(loaded([node]).submit("field"))
        for replacement in [
            [], [task("x", disabled=True)], [entry(value="x")], [task("y")],
        ]:
            editor = loaded([task()])
            editor.change("field", "x")
            editor.next_packet()
            editor.submit("field")
            ack(editor, replacement)
            self.assertIsNone(editor.next_packet())
            self.assertTrue(editor.warning)

    def test_rejection_cancels_submissions_without_losing_latest_edit(self):
        editor = loaded([task("Milk")])
        editor.submit("field")
        editor.next_packet()
        editor.change("field", "Tea")
        editor.submit("field")
        editor.change("field", "Coffee")
        editor.submit("field")
        ack(editor, error="Save failed")
        self.assertEqual(editor.displayed_value("field"), "Coffee")
        self.assertEqual(json.loads(editor.next_packet())["value"], "Coffee")
        ack(editor, [task("Coffee")])
        self.assertEqual(editor.warning, "Save failed")
        self.assertFalse(editor.busy)


def renderer():
    # Exercise GTK callbacks with synthetic controls and no display.
    view = render.Renderer.__new__(render.Renderer)
    view.editor = render.Editor()
    view.window, view.content, view.title = Mock(), Mock(), Mock()
    view.hint, view.error = Mock(), Mock()
    view.widgets, view.props, view.controls = {}, {}, {}
    view.applying = view.closed = view.failed = view.closing = False
    view.send = Mock()

    def widget(*_):
        control = Mock()
        control.get_text.return_value = ""
        control.get_active.return_value = False
        control.get_position.return_value = 0
        control.get_selection_bounds.return_value = ()
        return control

    view.make = Mock(side_effect=widget)
    return view


class NativeControlTests(unittest.TestCase):
    def test_desktop_shortcuts_are_independent_of_worker_channel(self):
        gtk, gdk, keys = MagicMock(), Mock(), Mock()
        window = gtk.Window.return_value
        channel = Mock()
        order = []
        window.connect.side_effect = lambda signal, *_: order.append(signal)
        keys.bind.side_effect = lambda *_: order.append("desktop")
        with patch.dict(sys.modules, keys=keys), \
                patch.object(render, "Gtk", gtk, create=True), \
                patch.object(render, "Gdk", gdk, create=True), \
                patch.object(render, "Pango", MagicMock(), create=True):
            view = render.Renderer(channel)
        keys.bind.assert_called_once()
        bound_window, bound_gdk, ready = keys.bind.call_args.args
        self.assertIs(bound_window, window)
        self.assertIs(bound_gdk, gdk)
        self.assertLess(order.index("desktop"), order.index("key-press-event"))
        self.assertFalse(ready())
        view.editor.ready = True
        self.assertTrue(ready())
        # A stalled edit or failed worker must not trap desktop navigation.
        view.editor.pending = Mock()
        self.assertTrue(ready())
        view.failed = True
        self.assertTrue(ready())
        view.closed = True
        self.assertFalse(ready())
        channel.send.assert_not_called()

    def test_text_navigation_and_escape_keep_native_behavior(self):
        view = renderer()
        view.request_close = Mock(return_value=True)
        gdk = Mock(KEY_Escape=0xff1b, KEY_d=ord("d"))
        with patch.object(render, "Gdk", gdk, create=True):
            for key, state in (
                (ord("x"), 0), (ord(" "), 0), (0xff09, 0),
                (0xfe20, 1), (0xff0d, 0),
            ):
                self.assertFalse(view.key(None, Mock(keyval=key, state=state)))
            self.assertTrue(view.key(None, Mock(keyval=gdk.KEY_Escape, state=0)))
        view.request_close.assert_called_once_with()
        view.send.assert_not_called()

    def test_native_toggle_rolls_back_on_rejection_without_echo(self):
        view = renderer()
        before = render.Scene.decode(wire(children=[checkbox()]))
        view.receive(before)
        row = view.controls["row-1"]
        view.send.reset_mock()
        row.get_active.return_value = True
        view.clicked(row, "row-1")
        view.send.assert_called_once_with(render.Action("row-1", "click").encode(0))
        row.set_active.reset_mock()
        row.set_active.side_effect = lambda _: view.clicked(row, "row-1")
        view.send.reset_mock()
        view.receive(render.Scene.decode(wire(
            children=before.children, error="Save failed",
        ), before))
        row.set_active.assert_called_once_with(False)
        view.send.assert_not_called()
        self.assertFalse(view.editor.busy)

    def test_reconcile_reuses_rows_without_dispatching_toggles(self):
        view = renderer()
        before = render.Scene.decode(wire(children=[checkbox(), checkbox("b")]))
        view.receive(before)
        row = view.controls["b"]
        row.get_active.return_value = False
        row.set_active.side_effect = lambda _: view.clicked(row, "b")
        view.editor.click("row-1")
        view.flush()
        view.send.reset_mock()
        view.receive(render.Scene.decode(
            wire(1, [checkbox("b", checked=True)], state="saved"), before,
        ))
        self.assertIs(view.controls["b"], row)
        row.get_accessible().set_name.assert_called_once_with("Milk")
        row.set_active.assert_called_once_with(True)
        view.send.assert_called_once_with(render.SAVED)
        self.assertFalse(view.editor.busy)

    def test_read_only_is_visible_and_insensitive(self):
        view = renderer()
        view.receive(render.Scene.decode(wire(
            children=[checkbox()], state="unavailable",
        )))
        view.controls["row-1"].set_sensitive.assert_called_with(False)
        self.assertIn("Read-only", view.error.set_text.call_args[0][0])
        view.send.assert_called_once_with(render.READY)

    def test_shortcut_activates_first_enabled_native_row(self):
        view = renderer()
        view.receive(render.Scene.decode(wire(children=[
            checkbox(disabled=True), checkbox("b"),
        ])))
        with patch("render.Gtk", create=True) as gtk, \
                patch("render.Gdk", create=True) as gdk:
            gtk.accelerator_get_default_mod_mask.return_value = 7
            gdk.ModifierType.CONTROL_MASK = 4
            gdk.KEY_d = 100
            self.assertTrue(view.key(None, Mock(keyval=100, state=4)))
        view.controls["row-1"].clicked.assert_not_called()
        view.controls["b"].clicked.assert_called_once_with()

    def test_close_waits_for_last_save_and_markers(self):
        view = renderer()
        before = render.Scene.decode(wire(children=[task()], state="restored"))
        view.receive(before)
        view.check_ready()
        self.assertEqual(view.send.call_args_list, [
            call(render.RESTORED), call(render.READY),
        ])
        field = view.controls["field"]
        field.get_text.return_value = "Tea"
        field.get_position.return_value = 3
        field.get_selection_bounds.return_value = ()
        view.changed(field, "field")
        view.submitted(field, "field")
        field.set_text.assert_called_with("")
        field.get_text.return_value = ""
        self.assertTrue(view.request_close())
        changed = render.Scene.decode(wire(1, [task("Tea")]), before)
        view.receive(changed)
        view.window.destroy.assert_not_called()
        self.assertEqual(view.send.call_args_list[-2], call(render.UPDATED))
        self.assertEqual(json.loads(view.send.call_args[0][0])["event"], "submit")
        view.receive(render.Scene.decode(wire(2, [task()], state="saved"), changed))
        self.assertEqual(view.send.call_args, call(render.SAVED))
        view.window.destroy.assert_called_once_with()

    def test_rejected_save_cancels_close_and_restores_input(self):
        view = renderer()
        before = render.Scene.decode(wire(children=[task("Tea")]))
        field = Mock()
        field.get_position.return_value = 0
        field.get_selection_bounds.return_value = ()
        field.get_text.return_value = ""
        view.make.side_effect = None
        view.make.return_value = field
        view.receive(before)
        view.submitted(field, "field")
        view.request_close()
        view.send.reset_mock()
        view.receive(render.Scene.decode(wire(
            children=before.children, error="Save failed",
        ), before))
        self.assertFalse(view.closing)
        self.assertFalse(view.editor.busy)
        view.error.set_text.assert_called_with("Save failed")
        view.window.destroy.assert_not_called()
        view.send.assert_not_called()
        field.set_text.assert_called_with("Tea")

    def test_disconnect_while_closing_stays_visible(self):
        view = renderer()
        view.receive(render.Scene.decode(wire(children=[checkbox()])))
        view.editor.click("row-1")
        view.flush()
        view.request_close()
        view.receive(None)
        view.content.set_sensitive.assert_called_with(False)
        self.assertTrue(view.failed)
        self.assertFalse(view.closing)
        view.window.destroy.assert_not_called()
        view.request_close()
        view.window.destroy.assert_called_once_with()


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
            render.RESTORED, render.READY, request, request, render.UPDATED,
            request, render.SAVED, b"",
        ]
        responses = [
            wire(state="restored"), wire(error="Retry"), wire(1),
            wire(2, state="saved"),
        ]
        reply = ([3], [], [])
        command = ([channel], [], [])
        events = [
            reply, command, command, command, reply, command, reply, command,
            command, reply, command, command,
        ]
        with patch("render.os.set_blocking"), \
                patch("render.write_packet") as write, \
                patch("render.os.read", side_effect=responses), \
                patch("render.select.select", side_effect=events):
            render.exchange(channel, child, deliver)

        self.assertEqual(write.call_args_list, [
            call(1, b"RESTORED\n"), call(1, b"READY\n"),
            call(4, request), call(4, request), call(1, b"UPDATED\n"),
            call(4, request), call(1, b"SAVED\n"),
        ])
        self.assertEqual(deliver.call_count, len(responses))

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
