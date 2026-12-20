"""No display or locker needed. The pipe tests use real Linux child processes."""
import subprocess
import sys
import unittest

from coordinator import Coordinator, LockFailure
from lab import confirmed, keys, session_events


class Protocol(unittest.TestCase):
    def test_nested_libwayland_and_rust_traces(self):
        locker = "[08:43:43.416930] {Default Queue} ext_session_lock_v1#3.locked()"
        wm = "[3172395.484][rs] <- river_window_manager_v1@3.session_locked, ()"
        self.assertEqual(session_events(wm), ["session_locked"])
        self.assertTrue(confirmed(locker, wm))
        self.assertFalse(confirmed(locker, wm + "\n" + wm.replace("locked", "unlocked")))
        self.assertFalse(confirmed(locker + "\next_session_lock_v1@3.finished, ()", wm))
        self.assertEqual(keys("wl_keyboard#69.key(11, 0, 1, 1)\n"
                              "wl_keyboard@69.key, (12, 0, 1, 0)"), 2)

    def test_requires_both_events(self):
        for marker in ("#", "@"):
            lock = f"ext_session_lock_v1{marker}7."
            wm = f"river_window_manager_v1{marker}4."
            ack = lock + "locked()"
            notice = wm + "session_locked()"
            self.assertTrue(confirmed(ack, notice))
            self.assertFalse(confirmed(lock + "get_lock_surface()", notice))
            self.assertFalse(confirmed(ack, ""))
            self.assertFalse(confirmed(ack, notice + "\n" + wm + "session_unlocked()"))
            for end in ("finished", "destroy", "unlock_and_destroy"):
                self.assertFalse(confirmed(ack + "\n" + lock + end + "()", notice))

    def test_only_keyboard_events_count(self):
        self.assertEqual(keys("wl_keyboard#5.keymap(1)\nwl_keyboard@3.enter(1)\n"
                              "zwp_virtual_keyboard_v1#1.key(1)\nwl_keyboard@5.key(1)"), 1)


class Gate(unittest.TestCase):
    def setUp(self):
        self.stops = []
        self.valid = True
        self.payload = b"\n"
        self.gate = Coordinator(self.launch, lambda: self.valid,
                                lambda: self.stops.append("terminated"))

    def launch(self, writer):
        program = (
            "import os, signal, sys\n"
            "fd = int(sys.argv[1])\n"
            "payload = bytes.fromhex(sys.argv[2])\n"
            "if payload:\n"
            "    os.write(fd, payload)\n"
            "    os.close(fd)\n"
            "signal.pause()\n"
        )
        child = subprocess.Popen([sys.executable, "-I", "-c", program, str(writer),
                                  self.payload.hex()], pass_fds=(writer,))
        self.addCleanup(child.wait, timeout=3)
        self.addCleanup(child.kill)
        return child

    def test_order_and_single_use(self):
        with self.gate as gate:
            gate.lock()
            gate.simulate_sleep()
            gate.simulate_resume()
            gate.verify_locked()
        with self.assertRaises(LockFailure):
            gate.lock()
        self.assertEqual(self.stops, ["terminated"])
        self.assertEqual(gate.events, ["lock-acknowledged", "simulated-sleep",
                                       "simulated-resume-locked", "still-locked",
                                       "session-terminated"])

    def test_invalid_transitions_terminate(self):
        for event in ("simulate_sleep", "simulate_resume", "verify_locked"):
            with self.subTest(event=event):
                gate = Coordinator(self.launch, lambda: True, lambda: self.stops.append(event))
                with self.assertRaises(LockFailure):
                    getattr(gate, event)()
                self.assertEqual(gate.events, ["session-terminated"])
                self.assertIn(event, self.stops)

    def test_no_resume_before_sleep(self):
        self.gate.lock()
        with self.assertRaises(LockFailure):
            self.gate.simulate_resume()
        self.assertEqual(self.gate.events, ["lock-acknowledged", "session-terminated"])

    def test_no_ack_timeout(self):
        self.payload = b""
        with self.assertRaisesRegex(LockFailure, "timed out"):
            self.gate.lock(timeout=0.1)
        self.assertEqual(self.gate.events, ["session-terminated"])

    def test_bad_ack(self):
        self.payload = b"x"
        with self.assertRaises(LockFailure):
            self.gate.lock()
        self.assertEqual(self.gate.events, ["session-terminated"])

    def test_no_protocol_ack(self):
        self.valid = False
        with self.assertRaises(LockFailure):
            self.gate.lock()
        self.assertEqual(self.gate.events, ["session-terminated"])

    def test_exit_during_confirmation(self):
        def confirm():
            self.gate.locker.kill()
            self.gate.locker.wait(timeout=3)
            return True

        self.gate.confirmed = confirm
        with self.assertRaises(LockFailure):
            self.gate.lock()
        self.assertEqual(self.gate.events, ["session-terminated"])

    def test_lost_lock_before_sleep(self):
        self.gate.lock()
        self.valid = False
        with self.assertRaises(LockFailure):
            self.gate.simulate_sleep()
        self.assertEqual(self.gate.events, ["lock-acknowledged", "session-terminated"])

    def test_crash_before_resume(self):
        self.gate.lock()
        self.gate.simulate_sleep()
        self.gate.locker.kill()
        self.gate.locker.wait(timeout=3)
        with self.assertRaises(LockFailure):
            self.gate.simulate_resume()
        self.assertEqual(self.gate.events, ["lock-acknowledged", "simulated-sleep",
                                            "session-terminated"])

    def test_launch_error(self):
        def missing(_):
            raise FileNotFoundError("missing locker")

        self.gate.launch = missing
        with self.assertRaises(FileNotFoundError):
            self.gate.lock()
        self.assertEqual(self.stops, ["terminated"])

    def test_external_failure_after_ack(self):
        with self.assertRaises(ValueError):
            with self.gate as gate:
                gate.lock()
                raise ValueError("lost test client")
        self.assertEqual(self.stops, ["terminated"])
