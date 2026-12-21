"""Desktop shortcut tests using synthetic GTK events and no display."""

import os
import stat
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import keys


class Gdk:
    class ModifierType:
        SHIFT_MASK = 1
        LOCK_MASK = 2
        CONTROL_MASK = 4
        MOD1_MASK = 8
        MOD2_MASK = 16
        MOD3_MASK = 32
        MOD4_MASK = 64
        MOD5_MASK = 128
        BUTTON1_MASK = 256
        SUPER_MASK = 1 << 26
        HYPER_MASK = 1 << 27
        META_MASK = 1 << 28

    KEY_1 = ord("1")
    KEY_2 = ord("2")
    KEY_space = ord(" ")
    KEY_Tab = 0xff09
    KEY_ISO_Left_Tab = 0xfe20


M = Gdk.ModifierType
ALT = M.MOD1_MASK
SHIFT = M.SHIFT_MASK
LOCKS = (0, M.LOCK_MASK, M.MOD2_MASK, M.LOCK_MASK | M.MOD2_MASK)
COMMANDS = (
    (Gdk.KEY_1, ALT, b"DESK 1\n"),
    (Gdk.KEY_2, ALT, b"DESK 2\n"),
    (Gdk.KEY_space, ALT, b"HOME\n"),
    (Gdk.KEY_Tab, ALT, b"NEXT\n"),
    (Gdk.KEY_Tab, ALT | SHIFT, b"PREV\n"),
    (Gdk.KEY_ISO_Left_Tab, ALT | SHIFT, b"PREV\n"),
    (Gdk.KEY_ISO_Left_Tab, ALT, b"PREV\n"),
)


def event(key, state):
    return SimpleNamespace(keyval=key, state=state)


class DecoderTests(unittest.TestCase):
    def test_commands_ignore_caps_and_num_lock(self):
        for key, state, line in COMMANDS:
            for locks in LOCKS:
                with self.subTest(key=key, state=state, locks=locks):
                    result = keys.shortcut(event(key, state | locks), Gdk)
                    self.assertEqual(result, line)
                    self.assertTrue(result.isascii())
                    self.assertEqual(result.count(b"\n"), 1)
                    self.assertTrue(result.endswith(b"\n"))

    def test_extra_modifiers_are_never_accepted(self):
        for key, state, _ in COMMANDS:
            for extra in (
                M.CONTROL_MASK, M.MOD3_MASK, M.MOD4_MASK, M.MOD5_MASK,
                M.BUTTON1_MASK, M.SUPER_MASK, M.HYPER_MASK, M.META_MASK,
                M.CONTROL_MASK | M.MOD5_MASK,
            ):
                with self.subTest(key=key, state=state, extra=extra):
                    self.assertIsNone(keys.shortcut(
                        event(key, state | extra | M.LOCK_MASK | M.MOD2_MASK), Gdk,
                    ))

    def test_shift_only_reverses_tab(self):
        for key in (Gdk.KEY_1, Gdk.KEY_2, Gdk.KEY_space):
            self.assertIsNone(keys.shortcut(event(key, ALT | SHIFT), Gdk))

    def test_unmodified_navigation_and_application_shortcuts_pass_through(self):
        for key in (
            Gdk.KEY_1, Gdk.KEY_2, Gdk.KEY_space, Gdk.KEY_Tab,
            Gdk.KEY_ISO_Left_Tab, ord("s"), ord("r"), ord("d"),
            ord("k"), ord("/"), 0xff0d, 0xff1b,
        ):
            for state in (0, SHIFT, M.CONTROL_MASK, M.CONTROL_MASK | SHIFT):
                for locks in LOCKS:
                    with self.subTest(key=key, state=state, locks=locks):
                        self.assertIsNone(keys.shortcut(event(key, state | locks), Gdk))

    def test_other_alt_input_is_unclaimed(self):
        for key in (ord("0"), ord("3"), ord("s"), ord("x"), ord("/"), 0xff1b):
            for state in (ALT, ALT | SHIFT):
                self.assertIsNone(keys.shortcut(event(key, state), Gdk))


class Window:
    def __init__(self):
        self.active = True
        self.handlers = {}

    def is_active(self):
        return self.active

    def connect(self, signal, handler):
        self.handlers[signal] = handler

    def press(self, key, state):
        return self.handlers["key-press-event"](self, event(key, state))

    def destroy(self):
        self.handlers["destroy"](self)


class ForwardingTests(unittest.TestCase):
    def setUp(self):
        self.window = Window()
        self.ready = Mock(return_value=True)
        replacement = patch.object(keys, "os")
        self.os = replacement.start()
        self.addCleanup(replacement.stop)
        self.os.O_WRONLY = os.O_WRONLY
        self.os.O_NONBLOCK = os.O_NONBLOCK
        self.os.fstat.return_value.st_mode = stat.S_IFIFO
        self.os.open.return_value = 42

    def bind(self):
        keys.bind(self.window, Gdk, self.ready)

    def test_independent_nonblocking_handle_and_cleanup(self):
        self.bind()
        self.os.fstat.assert_called_once_with(1)
        self.os.open.assert_called_once_with(
            "/proc/self/fd/1", os.O_WRONLY | os.O_NONBLOCK,
        )
        self.os.set_blocking.assert_not_called()
        self.os.dup.assert_not_called()
        for key, state, line in COMMANDS:
            with self.subTest(line=line):
                self.os.write.reset_mock()
                self.assertTrue(self.window.press(key, state))
                self.os.write.assert_called_once_with(42, line)
        self.window.destroy()
        self.os.close.assert_called_once_with(42)

    def test_ready_and_active_are_checked_for_each_key(self):
        self.bind()
        self.ready.return_value = False
        self.assertFalse(self.window.press(Gdk.KEY_1, ALT))
        self.ready.return_value = True
        self.window.active = False
        self.assertFalse(self.window.press(Gdk.KEY_1, ALT))
        self.os.write.assert_not_called()
        self.window.active = True
        self.assertTrue(self.window.press(Gdk.KEY_1, ALT))
        self.os.write.assert_called_once_with(42, b"DESK 1\n")

    def test_ordinary_input_avoids_writes_and_readiness_checks(self):
        self.bind()
        for key, state in (
            (ord("a"), 0), (Gdk.KEY_Tab, SHIFT), (Gdk.KEY_space, 0),
            (ord("s"), M.CONTROL_MASK), (ord("r"), M.CONTROL_MASK),
            (ord("d"), M.CONTROL_MASK), (Gdk.KEY_1, ALT | M.CONTROL_MASK),
        ):
            self.assertFalse(self.window.press(key, state))
        self.ready.assert_not_called()
        self.os.write.assert_not_called()

    def test_pressure_and_disconnect_do_not_retry_or_queue(self):
        self.bind()
        self.os.write.side_effect = [BlockingIOError(), BrokenPipeError(), 5]
        self.assertTrue(self.window.press(Gdk.KEY_1, ALT))
        self.assertTrue(self.window.press(Gdk.KEY_2, ALT))
        self.assertTrue(self.window.press(Gdk.KEY_space, ALT))
        self.assertEqual(
            [call.args for call in self.os.write.call_args_list],
            [(42, b"DESK 1\n"), (42, b"DESK 2\n"), (42, b"HOME\n")],
        )

    def test_no_supervisor_leaves_keyboard_untouched(self):
        for mode in (stat.S_IFREG, stat.S_IFCHR):
            self.os.fstat.return_value.st_mode = mode
            self.bind()
            self.assertFalse(self.window.handlers)
        self.os.open.assert_not_called()
        self.os.fstat.return_value.st_mode = stat.S_IFIFO
        self.os.open.side_effect = FileNotFoundError()
        self.bind()
        self.assertFalse(self.window.handlers)
        self.os.fstat.side_effect = OSError()
        self.bind()
        self.assertFalse(self.window.handlers)


@unittest.skipUnless(sys.platform == "linux", "guest uses Linux procfs")
class GuestPipeTests(unittest.TestCase):
    def test_real_pipe_preserves_stdout_flags_and_record_boundaries(self):
        reader, writer = os.pipe()
        self.addCleanup(os.close, reader)
        self.addCleanup(os.close, writer)
        os.set_blocking(reader, False)
        window = Window()
        keys.bind(window, Gdk, lambda: True, stdout=writer)
        self.assertIn("destroy", window.handlers)
        self.addCleanup(window.destroy)
        self.assertTrue(os.get_blocking(writer))
        os.write(writer, b"READY\n")
        self.assertTrue(window.press(Gdk.KEY_Tab, ALT))
        os.write(writer, b"SAVED\n")
        self.assertEqual(os.read(reader, 128), b"READY\nNEXT\nSAVED\n")
        self.assertTrue(os.get_blocking(writer))


if __name__ == "__main__":
    unittest.main()
