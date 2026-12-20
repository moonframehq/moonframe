"""No session, display or settings access."""
import unittest
from unittest.mock import ANY, Mock, call, patch

from gi.repository import GLib

from client import APPEARANCE, CHOOSER, DESKTOP, KEY, REQUEST, ROOT, Portal, Scope, Ticket


class ScopeTests(unittest.TestCase):
    def setUp(self):
        self.scope = Scope(":1.6")
        self.one = Ticket(":1.6", "/one")
        self.scope.begin(self.one)

    def test_close_is_terminal(self):
        self.assertTrue(self.scope.finish(self.one, "closed"))
        self.assertFalse(self.scope.finish(self.one, (0, True)))
        self.assertEqual(self.scope.result, "closed")

    def test_busy_and_late(self):
        two = Ticket(":1.6", "/two")
        with self.assertRaises(RuntimeError):
            self.scope.begin(two)
        self.assertTrue(self.scope.finish(self.one, (1, False)))
        self.scope.begin(two)
        self.assertFalse(self.scope.finish(self.one, (0, True)))
        self.assertFalse(self.scope.finish(Ticket(":1.7", two.path), (0, True)))
        self.assertEqual(self.scope.pending, two)
        self.assertTrue(self.scope.finish(two, (1, False)))

    def test_loss_drops_pending_and_settings(self):
        self.scope.setting(self.one.owner, APPEARANCE, KEY, 1)
        self.scope.setting(":1.7", APPEARANCE, KEY, 2)
        self.scope.setting(self.one.owner, "other", KEY, 2)
        self.scope.setting(self.one.owner, APPEARANCE, "other", 2)
        self.scope.retire(":1.7")
        self.assertEqual(self.scope.scheme, 1)
        self.scope.retire(self.one.owner)
        self.scope.setting(self.one.owner, APPEARANCE, KEY, 2)
        self.assertIsNone(self.scope.scheme)
        self.assertIsNone(self.scope.pending)
        self.assertFalse(self.scope.finish(self.one, (0, True)))
        with self.assertRaises(RuntimeError):
            self.scope.begin(self.one)

    def test_replacement_rejects_old_sender_even_at_same_path(self):
        new = Scope(":1.7")
        fresh = Ticket(":1.7", self.one.path)
        new.begin(fresh)
        new.retire(self.one.owner)
        self.assertFalse(new.finish(self.one, (1, False)))
        self.assertEqual(new.pending, fresh)


class PortalTests(unittest.TestCase):
    def setUp(self):
        self.bus = Mock()
        self.bus.get_unique_name.return_value = ":1.4"
        self.owner = ":1.9"
        owner = patch("client.current_owner", return_value=self.owner)
        self.addCleanup(owner.stop)
        owner.start()
        token = patch("client.token_hex", return_value="ab")
        self.addCleanup(token.stop)
        token.start()
        self.path = ROOT + "/request/1_4/meridian_ab"
        self.portal = Portal(self.bus, self.owner)
        self.addCleanup(self.portal.disconnect)

    def test_early_response_then_duplicate(self):
        def reply(status):
            self.portal.response(self.bus, self.owner, self.path, REQUEST, "Response",
                                 GLib.Variant("(ua{sv})", (status, {})))

        def early(*args):
            reply(1)
            return (self.path,)

        with patch("client.call", side_effect=early):
            ticket = self.portal.open()
        reply(0)
        self.assertEqual(self.portal.scope.result, (1, False))
        self.assertFalse(self.portal.cancel(ticket))

    def test_open_failure_clears_pending_and_preserves_original_error(self):
        for cleanup in (GLib.Error("Close failed"), ()):
            with self.subTest(close_failed=isinstance(cleanup, GLib.Error)):
                original = GLib.Error("OpenFile failed")
                with patch("client.call", side_effect=[original, cleanup]) as method:
                    with self.assertRaises(GLib.Error) as raised:
                        self.portal.open()
                self.assertIs(raised.exception, original)
                self.assertIsNone(self.portal.scope.pending)
                self.assertEqual(method.call_args_list, [
                    call(self.bus, self.owner, ROOT, CHOOSER, "OpenFile", ANY, "(o)"),
                    call(self.bus, self.owner, self.path, REQUEST, "Close", None, "()"),
                ])

    def test_close_pins_unique_destination_and_disarms_before_call(self):
        with patch("client.call", return_value=(self.path,)):
            ticket = self.portal.open()

        def close(*args):
            self.assertEqual(args, (self.bus, self.owner, self.path, REQUEST, "Close", None, "()"))
            self.assertIsNone(self.portal.scope.pending)

        with patch("client.call", side_effect=close) as method:
            self.assertTrue(self.portal.cancel(ticket))
            self.assertFalse(self.portal.cancel(ticket))
            method.assert_called_once()

    def test_direct_owner_replacement(self):
        with patch("client.call", return_value=(self.path,)):
            ticket = self.portal.open()
        change = GLib.Variant("(sss)", (DESKTOP, self.owner, ":1.10"))
        self.portal.changed(self.bus, None, None, None, None, change)
        self.assertFalse(self.portal.cancel(ticket))
        with self.assertRaises(RuntimeError):
            self.portal.open()
