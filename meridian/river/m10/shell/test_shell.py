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

    def snapshot(self, running=(), notice=""):
        self.channel.recv.return_value = json.dumps(
            dict(running=running, notice=notice), ensure_ascii=False
        ).encode()
        self.session.refresh()

    def test_waits_for_real_state(self):
        for action in shell.SHORTCUTS.values():
            self.session.request(action)
        self.channel.send.assert_not_called()
        self.snapshot(["files"], "Saved • Field notes")
        self.assertEqual(self.session.state.notice, "Saved • Field notes")
        self.assertEqual(self.session.state.running, {"files"})
        self.snapshot()
        self.assertFalse(self.session.state.running)
        self.assertEqual(self.session.state.notice, "")

    def test_no_duplicates_or_power_off_until_last_app_closes(self):
        for running in (["notes"], ["files", "notes"], ["notes", "files", "tasks"],
                        ["files"], ["tasks"]):
            self.snapshot(running)
            for target in running + ["shutdown", "terminal"]:
                self.session.request(target)
            self.channel.send.assert_not_called()
        self.snapshot()
        packet = b'{"action":"shutdown"}'
        self.channel.send.return_value = len(packet)
        self.session.request(shell.SHORTCUTS["q"])
        self.session.request("shutdown")
        self.channel.send.assert_called_once_with(packet)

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
        extra = dict(id="tracker", title="Tracker", detail="Track a goal",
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
        self.session = extended.Session(self.channel)
        self.snapshot()
        self.channel.send.side_effect = len
        self.session.request(extended.SHORTCUTS["g"])
        self.channel.send.assert_called_once_with(b'{"action":"launch","app":"tracker"}')
        self.snapshot(["tracker"])
        self.assertEqual(self.session.state.indicator("tracker"), "running")
        self.assertTrue(self.session.state.allows("split"))
        self.assertFalse(self.session.state.allows("shutdown"))

    def test_full_desktop_blocks_shortcuts_and_clicks_until_a_tile_closes(self):
        for running in combinations(shell.APPS, 3):
            with self.subTest(running=running):
                self.snapshot(running)
                self.channel.send.reset_mock()
                self.channel.send.side_effect = len
                for app, item in shell.APPS.items():
                    expected = "running" if app in running else "full"
                    self.assertEqual(self.session.state.indicator(app), expected)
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
        self.session.request(shell.SHORTCUTS["t"])
        self.channel.send.assert_not_called()
        self.snapshot(["notes", "files"], "Tasks stopped unexpectedly")
        self.channel.send.side_effect = len
        self.session.request(shell.SHORTCUTS["t"])
        self.channel.send.assert_called_once_with(b'{"action":"launch","app":"tasks"}')
        self.assertEqual(self.session.pending, "tasks")

    def test_bad_state_never_becomes_an_empty_desktop(self):
        for packet in (
            b"\xff", b"{", b"[]", b"{}", b'{"running":[]}',
            b'{"running":["files","files"],"notice":""}',
            b'{"running":["notes","tasks","convert","tally"],"notice":""}',
            b'{"running":["other"],"notice":""}',
            b'{"running":[{}],"notice":""}',
            b'{"running":"notes","notice":""}',
            b'{"running":[],"notice":false}',
            b'{"running":[],"notice":"\\u0000"}',
            b'{"running":[],"notice":"\\ud800"}',
            b'{"running":[],"notice":""}'.ljust(1024),
        ):
            with self.subTest(packet=packet[:60]):
                self.channel.recv.return_value = packet
                with self.assertRaises(ValueError):
                    self.session.refresh()
                self.assertIsNone(self.session.state)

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
            host.send(b'{"running":["notes"],"notice":""}'.ljust(1023))
            host.send(b'{"running":["notes","files"],"notice":""}')
            session.refresh()
            session.request("files")
            self.assertEqual(host.recv(1024), b'{"action":"launch","app":"files"}')
            session.refresh()
            self.assertEqual(session.state.running, {"notes", "files"})


if __name__ == "__main__":
    unittest.main()
