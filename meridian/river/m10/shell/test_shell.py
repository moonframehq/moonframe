"""Desktop protocol tests. No display, GI bindings or guest required."""

import importlib.util
import json
from itertools import combinations
from pathlib import Path
import socket
import sys
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "m14"))
import registry
import shell


class DesktopTests(unittest.TestCase):
    def setUp(self):
        # Model record boundaries even on hosts without Unix SOCK_SEQPACKET.
        self.channel = Mock()
        self.session = shell.Session(self.channel)

    def snapshot(self, running=(), notice="", *, other=(), desk=1, focused=None):
        self.channel.recv.return_value = json.dumps(
            dict(running=running, other=other, desk=desk, focused=focused, notice=notice),
            ensure_ascii=False,
        ).encode()
        self.session.refresh()

    def test_waits_for_real_state(self):
        for action in (*shell.SHORTCUTS.values(), *shell.REQUESTS):
            self.session.request(action)
        self.channel.send.assert_not_called()
        self.snapshot(["files"], "Saved • Field notes")
        self.assertEqual(self.session.state.notice, "Saved • Field notes")
        self.assertEqual(self.session.state.running, {"files"})
        self.snapshot()
        self.assertFalse(self.session.state.running)
        self.assertEqual(self.session.state.notice, "")

    def test_no_power_off_until_both_desks_are_empty(self):
        for running, other in ((["notes"], []), ([], ["files"]),
                               (["notes", "files"], ["tasks"]),
                               (["notes", "files", "tasks"], ["convert", "tally", "split"])):
            self.snapshot(running, other=other)
            for target in ("shutdown", "terminal", shell.SHORTCUTS["q"]):
                self.session.request(target)
            self.channel.send.assert_not_called()
        self.snapshot()
        packet = b'{"action":"shutdown"}'
        self.channel.send.return_value = len(packet)
        self.session.request(shell.SHORTCUTS["q"])
        self.session.request("shutdown")
        self.channel.send.assert_called_once_with(packet)

    def test_snapshot_desks_and_focus_are_authoritative(self):
        self.snapshot(["notes", "tasks"], other=["files"], desk=2, focused="tasks")
        state = self.session.state
        self.assertEqual(state.count(1), 1)
        self.assertEqual(state.count(2), 2)
        self.assertEqual(state.indicator("tasks"), "current")
        self.assertEqual(state.indicator("notes"), "running")
        self.assertEqual(state.indicator("files"), "other")
        self.assertEqual(state.indicator("split"), "available")
        self.snapshot(["notes", "tasks"], other=["files"], desk=2, focused="notes")
        self.assertEqual(self.session.state.indicator("notes"), "current")
        self.assertEqual(self.session.state.indicator("tasks"), "running")
        self.snapshot(["files"], other=["notes", "tasks"], desk=1)
        self.assertEqual(self.session.state.indicator("files"), "running")
        self.assertIsNone(self.session.state.focused)
        self.assertEqual(self.session.state.indicator("tasks"), "other")

    def test_running_rows_focus_on_either_desk_even_at_capacity(self):
        self.channel.send.side_effect = len
        for target in ("notes", "tasks", "convert", "split"):
            with self.subTest(target=target):
                self.snapshot(["notes", "files", "tasks"], focused="tasks",
                              other=["convert", "tally", "split"])
                self.channel.send.reset_mock()
                self.session.request(target)
                self.session.request("shutdown")
                self.session.request(shell.Control.NEXT)
                expected = b'{"action":"focus","app":"' + target.encode() + b'"}'
                self.channel.send.assert_called_once_with(expected)
                self.assertEqual(self.session.pending, target)

    def test_desktop_shortcuts_and_packets(self):
        self.channel.send.side_effect = len
        cases = (
            ("1", False, b'{"action":"desk","desk":1}'),
            ("2", False, b'{"action":"desk","desk":2}'),
            ("Tab", False, b'{"action":"cycle","direction":1}'),
            ("Tab", True, b'{"action":"cycle","direction":-1}'),
            ("ISO_Left_Tab", True, b'{"action":"cycle","direction":-1}'),
            ("ISO_Left_Tab", False, b'{"action":"cycle","direction":-1}'),
            ("space", False, b'{"action":"home"}'),
        )
        for key, shift, expected in cases:
            with self.subTest(key=key, shift=shift):
                self.snapshot(["tasks"], other=["convert"])
                self.channel.send.reset_mock()
                target = shell.shortcut(key, alt=True, shift=shift)
                self.session.request(target)
                self.session.request("notes")
                self.channel.send.assert_called_once_with(expected)
                self.snapshot(["tasks"], other=["convert"])
                self.assertIsNone(self.session.pending)
        for desk, control in shell.DESK_CONTROLS.items():
            self.assertEqual(control, shell.shortcut(str(desk), alt=True))

    def test_search_and_typing_shortcuts(self):
        self.assertEqual(shell.shortcut("slash"), shell.Control.SEARCH)
        self.assertEqual(shell.shortcut("k", ctrl=True), shell.Control.SEARCH)
        self.assertEqual(shell.shortcut("Escape", typing=True), shell.Control.CLEAR)
        self.assertEqual(shell.shortcut("Escape"), shell.Control.CLEAR)
        self.assertEqual(shell.shortcut("t", shift=True), "tasks")
        for key in (*shell.SHORTCUTS, "slash", "Return", "Tab", "space"):
            self.assertIsNone(shell.shortcut(key, typing=True))
        for key in ("1", "2", "space", "Tab", "ISO_Left_Tab"):
            self.assertIsNone(shell.shortcut(key, alt=True, typing=True))
        self.assertIsNone(shell.shortcut("k", ctrl=True, typing=True))
        self.assertIsNone(shell.shortcut("q", ctrl=True))
        self.assertIsNone(shell.shortcut("t", alt=True))
        self.assertIsNone(shell.shortcut("Tab", ctrl=True, alt=True))
        self.assertIsNone(shell.shortcut("1", alt=True, shift=True))
        self.assertIsNone(shell.shortcut("Tab"))
        self.assertIsNone(shell.shortcut("Return"))
        self.snapshot()
        for target in (shell.Control.SEARCH, shell.Control.CLEAR, None):
            self.session.request(target)
        self.channel.send.assert_not_called()

    def test_search_matches_catalog_in_order_and_activates_first(self):
        self.assertEqual(shell.matches(""), list(shell.APPS))
        self.assertEqual(shell.matches("   "), list(shell.APPS))
        self.assertEqual(shell.matches("  FIELD  "), ["notes"])
        self.assertEqual(shell.matches("DOCuments"), ["files"])
        self.assertEqual(shell.matches("to-DOS"), ["tasks"])
        self.assertEqual(shell.matches("keep count"), ["tally"])
        self.assertEqual(shell.matches("bill"), ["split"])
        self.assertEqual(shell.matches("no such app"), [])
        self.assertIsNone(shell.first_match("no such app"))
        self.assertEqual(shell.first_match(""), next(iter(shell.APPS)))
        self.assertEqual(shell.first_match("t"), "notes")
        self.channel.send.side_effect = len
        self.snapshot(other=["tasks"])
        self.session.request(shell.first_match("to-dos"))
        self.channel.send.assert_called_once_with(b'{"action":"focus","app":"tasks"}')
        self.channel.send.reset_mock()
        self.snapshot(["notes", "files", "tasks"])
        self.session.request(shell.first_match("bill"))
        self.channel.send.assert_not_called()
        self.snapshot(["notes", "tasks"])
        self.session.request(shell.first_match("bill"))
        self.channel.send.assert_called_once_with(b'{"action":"launch","app":"split"}')

    def test_launch_and_immediate_shutdown(self):
        for key, app in (("n", "notes"), ("f", "files"), ("t", "tasks"),
                         ("c", "convert"), ("a", "tally"), ("s", "split")):
            with self.subTest(app=app):
                self.snapshot()
                self.channel.send.reset_mock()
                packet = b'{"action":"launch","app":"' + app.encode() + b'"}'
                self.channel.send.return_value = len(packet)
                self.session.request(shell.SHORTCUTS[key])
                self.assertFalse(self.session.state.running)
                self.session.request(app)
                self.session.request("shutdown")
                self.channel.send.assert_called_once_with(packet)
                self.snapshot(notice="Could not start")
                self.assertIsNone(self.session.pending)

    def test_catalog_artwork_draws_without_a_display(self):
        for item in registry.APPS:
            with self.subTest(icon=item["icon"]):
                context = Mock()
                shell.draw_icon(None, context, item["icon"])
                context.fill.assert_called()

    def test_added_panel_reuses_artwork_and_routes_by_id(self):
        extra = dict(id="tracker", title="Goals", detail="Record progress",
                     key="G", icon="split", kind="panel")
        catalog = [*registry.APPS, extra]
        # Exercise the installed import path without mutating the live shell.
        spec = importlib.util.spec_from_file_location("extended_shell", shell.__file__)
        extended = importlib.util.module_from_spec(spec)
        with patch.object(registry, "APPS", catalog), patch.dict(sys.modules, {spec.name: extended}):
            spec.loader.exec_module(extended)
        self.assertEqual(list(extended.APPS.values()), catalog)
        self.assertGreater(len(extended.APPS), extended.VISIBLE_ROWS)
        self.assertEqual(extended.SHORTCUTS["g"], "tracker")
        self.assertEqual(extended.SHORTCUTS["q"], "shutdown")
        self.assertEqual(extended.matches("TRACKER"), ["tracker"])
        self.assertEqual(extended.matches("goals"), ["tracker"])
        self.assertEqual(extended.matches("progress"), ["tracker"])
        self.session = extended.Session(self.channel)
        self.snapshot()
        self.channel.send.side_effect = len
        self.session.request(extended.SHORTCUTS["g"])
        self.channel.send.assert_called_once_with(b'{"action":"launch","app":"tracker"}')
        self.snapshot(["tracker"])
        self.assertEqual(self.session.state.indicator("tracker"), "running")
        self.assertTrue(self.session.state.allows("split"))
        self.assertFalse(self.session.state.allows("shutdown"))

    def test_full_desk_only_blocks_new_launches_until_a_tile_closes(self):
        for running in combinations(shell.APPS, 3):
            with self.subTest(running=running):
                self.snapshot(running)
                self.channel.send.reset_mock()
                self.channel.send.side_effect = len
                for app, item in shell.APPS.items():
                    expected = "running" if app in running else "full"
                    self.assertEqual(self.session.state.indicator(app), expected)
                    if app in running:
                        self.assertEqual(self.session.state.action(app),
                                         {"action": "focus", "app": app})
                    else:
                        self.session.request(app)
                        self.session.request(shell.SHORTCUTS[item["key"].lower()])
                self.session.request("shutdown")
                self.channel.send.assert_not_called()
                replacement = next(app for app in shell.APPS if app not in running)
                self.snapshot(running[1:])
                self.assertEqual(self.session.state.indicator(replacement), "available")
                self.session.request(replacement)
                self.channel.send.assert_called_once()
                self.assertEqual(self.session.pending, replacement)

    def test_tasks_reopens_after_crash_with_other_apps_running(self):
        self.snapshot(["notes", "files", "tasks"])
        self.channel.send.side_effect = len
        self.session.request(shell.SHORTCUTS["t"])
        self.channel.send.assert_called_once_with(b'{"action":"focus","app":"tasks"}')
        self.channel.send.reset_mock()
        self.snapshot(["notes", "files"], "Tasks stopped unexpectedly")
        self.session.request(shell.SHORTCUTS["t"])
        self.channel.send.assert_called_once_with(b'{"action":"launch","app":"tasks"}')
        self.assertEqual(self.session.pending, "tasks")

    def test_bad_state_never_becomes_an_empty_desktop(self):
        valid = dict(running=["notes"], other=["files"], desk=1, focused=None, notice="")
        self.snapshot(["notes"], other=["files"])
        previous = self.session.state
        for change in (
            {"running": ["files"]},
            {"running": ["notes", "notes"]},
            {"running": ["tasks", "notes"]},
            {"running": ["notes", "tasks", "convert", "tally"]},
            {"running": ["unknown"]},
            {"running": [{}]},
            {"running": "notes"},
            {"other": ["files", "files"]},
            {"other": ["tasks", "files"]},
            {"other": ["files", "tasks", "convert", "tally"]},
            {"other": ["unknown"]},
            {"other": [None]},
            {"other": None},
            {"desk": True}, {"desk": 1.0}, {"desk": "2"}, {"desk": 0}, {"desk": 3},
            {"focused": "files"}, {"focused": "unknown"}, {"focused": []},
            {"focused": False}, {"focused": ""},
            {"notice": False}, {"notice": "\0"}, {"notice": "\ud800"},
            {"extra": 1},
        ):
            with self.subTest(change=change):
                self.channel.recv.return_value = json.dumps({**valid, **change}).encode()
                with self.assertRaises(ValueError):
                    self.session.refresh()
                self.assertIs(self.session.state, previous)
        for field in valid:
            incomplete = valid.copy()
            del incomplete[field]
            self.channel.recv.return_value = json.dumps(incomplete).encode()
            with self.assertRaises(ValueError):
                self.session.refresh()
            self.assertIs(self.session.state, previous)
        packet = json.dumps(valid).encode()
        for packet in (
            b"\xff", b"{", b"[]", b"{}", b'{"running":[]}',
            b'{"running":[],"notice":""}',
            b'{"desk":1,' + packet[1:],
            packet.ljust(shell.LIMIT),
        ):
            with self.subTest(packet=packet[:60]):
                self.channel.recv.return_value = packet
                with self.assertRaises(ValueError):
                    self.session.refresh()
                self.assertIs(self.session.state, previous)

    def test_disconnect_and_short_write(self):
        self.channel.recv.return_value = b""
        with self.assertRaises(ConnectionError):
            self.session.refresh()
        self.snapshot()
        self.channel.send.return_value = 1
        with self.assertRaises(ConnectionError):
            self.session.request("notes")
        self.channel.send.side_effect = BrokenPipeError()
        with self.assertRaises(BrokenPipeError):
            self.session.request("files")

    def test_records_stay_separate(self):
        try:
            host, guest = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        except (AttributeError, OSError) as exc:
            self.skipTest(str(exc))
        with host, guest:
            host.setblocking(False)
            guest.setblocking(False)
            session = shell.Session(guest)
            initial = dict(running=["notes"], other=["tasks"], desk=1,
                           focused=None, notice="")
            host.send(json.dumps(initial).encode().ljust(shell.LIMIT - 1))
            host.send(json.dumps({**initial, "running": ["notes", "files"],
                                  "focused": "files"}).encode())
            session.refresh()
            session.request("files")
            self.assertEqual(host.recv(1024), b'{"action":"launch","app":"files"}')
            session.refresh()
            self.assertEqual(session.state.running, {"notes", "files"})
            self.assertEqual(session.state.other, {"tasks"})
            self.assertEqual(session.state.focused, "files")


if __name__ == "__main__":
    unittest.main()
