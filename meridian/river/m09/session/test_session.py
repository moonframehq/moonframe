"""Exercise the M09 contract without starting a compositor or opening a device."""

from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import struct
import unittest
from unittest.mock import MagicMock, Mock, call, patch

import session


INIT = dict(PATH="/usr/bin:/bin", HOME="/home/lab", XDG_RUNTIME_DIR="/run/user/1000",
            LIBSEAT_BACKEND="seatd")
ROOT = Path("/run/user/1000/m09-test")
TRACE = (
    "bound river_window_manager_v1 version=6",
    "output size=1024x768",
    "render_finish windows=0",
    "map id=1 at=0,0 actual=1024x768 clip=1024x768",
    "render_finish windows=1",
    "focus id=2",
    "manage_finish windows=2",
    "map id=2 at=512,0 actual=512x768 clip=512x768",
    "render_finish windows=2",
)


class GuestTests(unittest.TestCase):
    def test_exact_flags_and_both_uids(self):
        lab = "console=ttyAMA0 meridian.lab=1"
        self.assertFalse(session.guest_mode(lab + " meridian.interactive=10", 1000, 1000))
        self.assertTrue(session.guest_mode(lab + " meridian.interactive=1", 1000, 1000))
        for args in [("meridian.interactive=1", 1000, 1000), (lab + "0", 1000, 1000),
                     ("xmeridian.lab=1", 1000, 1000), (lab, 0, 1000), (lab, 1000, 0)]:
            with self.subTest(args=args), self.assertRaises(RuntimeError):
                session.guest_mode(*args)

    def test_private_runtime_without_inherited_display(self):
        source = dict(INIT, DISPLAY=":0", WAYLAND_DISPLAY="wayland-0", WAYLAND_SOCKET="3",
                      WLR_BACKENDS="wayland", XDG_CONFIG_HOME="/other")
        env = session.environment(source, ROOT)
        self.assertEqual(env["XDG_RUNTIME_DIR"], str(ROOT))
        self.assertEqual(env["XDG_CONFIG_HOME"], str(ROOT))
        for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "WLR_BACKENDS"):
            self.assertNotIn(key, env)
        for override in [dict(LIBSEAT_BACKEND="logind"), dict(XDG_RUNTIME_DIR="/tmp")]:
            with self.assertRaises(RuntimeError):
                session.environment(dict(INIT, **override), ROOT)

    @patch.object(session.socket, "SO_PEERCRED", 17, create=True)
    def test_wayland_peer_must_match_river_and_guest(self):
        sock = Mock()
        sock.getsockopt.return_value = struct.pack("3i", 42, 1000, 100)
        session.authenticate(sock, 42)
        sock.getsockopt.assert_called_once_with(session.socket.SOL_SOCKET, 17, 12)
        for pid, uid in [(41, 1000), (42, 0)]:
            sock.getsockopt.return_value = struct.pack("3i", pid, uid, 100)
            with self.assertRaises(RuntimeError):
                session.authenticate(sock, 42)

    def test_named_foot_clients_run_only_the_fixed_program(self):
        for name, color in [("Workspace", "204080"), ("Console", "207050")]:
            argv = session.foot_command(name)
            self.assertEqual(argv[0], "foot")
            self.assertIn("colors-dark.background=" + color, argv)
            self.assertIn(name, session.banner(name))
            self.assertEqual(argv[-5:], ["/usr/bin/python3", "-I", "-B",
                                         "/opt/meridian/session.py", name])

    def test_only_exact_complete_lines_produce_events(self):
        event, text = session.reply(b"meridian\n")
        self.assertEqual(event, b"input")
        self.assertIn("Meridian received", text)
        self.assertEqual(session.reply(b"quit\n")[0], b"quit")
        for line in [b"meridian", b"Meridian\n", b"quit \n", b"quit; id\n",
                     b"$(id)\n", b"\x1b[2J\n", b"\xff\n"]:
            event, text = session.reply(line)
            self.assertIsNone(event)
            self.assertEqual(text, "Enter meridian or quit.")


class StartupTests(unittest.TestCase):
    def test_launch_order_and_late_prompt(self):
        startup = session.Startup()
        startup.prompts.add("Workspace")
        actions = []
        for line in TRACE:
            for _ in range(2):
                action = startup.trace(line)
                if action:
                    actions.append(action)
                self.assertFalse(startup.ready())
        self.assertEqual(actions, ["Workspace", "Console", "tiled"])
        startup.prompts.add("Console")
        self.assertTrue(startup.ready())

    def test_early_prompts_cannot_replace_focus_map_or_render(self):
        for missing in TRACE:
            with self.subTest(missing=missing):
                startup = session.Startup()
                startup.prompts.update(session.PANES)
                for line in TRACE:
                    if line != missing:
                        startup.trace(line)
                self.assertFalse(startup.ready())


class SupervisorTests(unittest.TestCase):
    def drive(self, interactive=False, inputs=(b"input", b"input", b"quit"), finished=True):
        # Simulate pipe reads and control datagrams, including a split WM line.
        children = {}
        output = StringIO()
        with patch.dict(session.os.environ, INIT), patch.object(session, "log"), \
                patch.object(session.subprocess, "Popen") as spawn, \
                patch.object(session, "connect_river") as connect, \
                patch.object(session.socket, "socket") as make_socket, \
                patch.object(session.selectors, "DefaultSelector") as selector, \
                patch.object(session.os, "read") as read, redirect_stdout(output):
            connect.return_value = ("wayland-7", MagicMock())
            control = make_socket.return_value.__enter__.return_value
            events = selector.return_value.__enter__.return_value
            spawn.side_effect = lambda *a, **kw: Mock(wait=Mock(return_value=0))
            wm = Mock(data="wm")
            packet = Mock(fileobj=control)
            packets = [(b"prompt", str(ROOT / name)) for name in session.PANES]
            packets += [(event, str(ROOT / "Console")) for event in inputs]
            control.recvfrom.side_effect = packets
            trace = ("\n".join(TRACE) + "\n").encode()
            read.side_effect = [trace[:-3], trace[-3:], b"finished\n" if finished else b"stop\n",
                                b"", b"", b""]
            keys = [wm, packet, packet, wm] + [packet] * len(inputs)
            keys += [wm, Mock(data="Workspace"), Mock(data="Console"), wm]
            events.select.side_effect = [[(key, 1)] for key in keys]
            session.supervise(ROOT, interactive, children)
            river, wm_call, *clients = spawn.call_args_list
            self.assertIn("-no-xwayland", river.args[0])
            self.assertEqual(river.kwargs["env"]["WLR_BACKENDS"], "drm,libinput")
            self.assertEqual(river.kwargs["env"]["WLR_RENDERER"], "pixman")
            self.assertEqual(river.kwargs["env"]["LIBSEAT_BACKEND"], "seatd")
            self.assertEqual(wm_call.args[0], ["/usr/bin/meridian-river"])
            self.assertIs(wm_call.kwargs["stdin"], connect.return_value[1])
            self.assertNotIn("WAYLAND_DISPLAY", wm_call.kwargs["env"])
            self.assertEqual([c.args[0][-1] for c in clients], ["Workspace", "Console"])
            for client in clients:
                self.assertEqual(client.kwargs["env"]["WAYLAND_DISPLAY"], "wayland-7")
            control.sendto.assert_has_calls([call(b"stop", str(ROOT / name))
                                             for name in session.PANES], any_order=True)
            self.assertEqual(set(children), {"river"})
            self.assertEqual(call(None) in events.select.call_args_list, interactive)
        return output.getvalue()

    def test_serial_markers_once_and_orderly_shutdown(self):
        self.assertEqual(self.drive(), "M09 READY\nM09 INPUT\n")

    def test_only_interactive_can_quit_without_confirmation(self):
        with self.assertRaisesRegex(RuntimeError, "quit before"):
            self.drive(inputs=(b"quit",))
        self.assertEqual(self.drive(interactive=True, inputs=(b"quit",)), "M09 READY\n")

    def test_wm_must_acknowledge_stop(self):
        with self.assertRaisesRegex(RuntimeError, "finished"):
            self.drive(finished=False)
