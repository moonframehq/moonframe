"""Drive the guest supervisor with fake processes and the plain WM's wire traces."""

from contextlib import ExitStack, redirect_stdout
import importlib.util
import io
import json
from pathlib import Path
import signal
import subprocess
import sys
import unittest
from unittest.mock import MagicMock, Mock, call, patch


HERE = Path(__file__).resolve().parent


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    with patch.dict(sys.modules, {name: module}):
        spec.loader.exec_module(module)
    return module


base = load("base_session", HERE.parents[1] / "m09/session/session.py")
with patch.object(sys, "path", [str(HERE.parents[1] / "m14"), *sys.path]), \
        patch.dict(sys.modules, base_session=base):
    session = load("m10_session", HERE / "session.py")


INIT = dict(PATH="/usr/bin:/bin", HOME="/home/meridian", XDG_RUNTIME_DIR="/run/user/1000",
            LIBSEAT_BACKEND="seatd", DISPLAY=":1", WAYLAND_SOCKET="6", MERIDIAN_FD="99")
ROOT = Path("/run/user/1000/m10-test")
BOOT = (b"bound river_window_manager_v1 version=6\noutput size=1280x720\n"
        b"manage_finish windows=0\nrender_finish windows=0\n")
NOTES = b'{"action":"launch","app":"notes"}'
FILES = b'{"action":"launch","app":"files"}'
TASKS = b'{"action":"launch","app":"tasks"}'
CONVERT = b'{"action":"launch","app":"convert"}'
TALLY = b'{"action":"launch","app":"tally"}'
QUIT = b'{"action":"shutdown"}'


class Contract(unittest.TestCase):
    def test_both_flags_and_both_uids(self):
        flags = "meridian.lab=1 meridian.m10=1"
        session.require_guest(flags, 1000, 1000)
        for args in [(flags + "0", 1000, 1000), ("meridian.lab=1", 1000, 1000),
                     ("meridian.m10=1", 1000, 1000), (flags, 0, 1000), (flags, 1000, 0)]:
            with self.subTest(args=args), self.assertRaises(RuntimeError):
                session.require_guest(*args)

    def test_allowlist(self):
        self.assertEqual(list(session.APPS), [app["id"] for app in session.CATALOG])
        for app in session.CATALOG:
            packet = json.dumps(dict(action="launch", app=app["id"])).encode()
            self.assertEqual(session.request(packet), app["id"])
        self.assertEqual(session.request(QUIT), "shutdown")
        for packet in [QUIT.ljust(1024), b"\xff", b"[]", b"null", NOTES + FILES,
                       b'{"action":"launch","app":"shutdown"}',
                       b'{"action":"launch","app":"shell"}',
                       b'{"action":"launch","app":"split","kind":"saved"}',
                       b'{"action":"launch","app":"sh"}', b'{"action":"shutdown","app":null}',
                       b'{"action":"launch","app":"notes","args":[]}',
                       b'{"action":"launch","app":"tasks","text":"private"}',
                       b'{"action":"launch","app":"meridian-tasks"}',
                       b'{"action":"launch","app":"convert","path":"/tmp/main.luau"}',
                       b'{"action":"launch","app":"tally","args":["other"]}',
                       b'{"action":"launch","app":"../tally"}',
                       b'{"action":"launch","app":"render.py"}',
                       b'{"action":"exec","action":"shutdown"}',
                       b'{"action":"launch","app":["notes"]}']:
            with self.subTest(packet=packet):
                self.assertIsNone(session.request(packet))

    def test_future_panel_uses_only_its_id_as_an_argument(self):
        entry = dict(id="timer-2", title="Tea Timer", detail="Count down",
                     key="R", icon="notes", kind="panel")
        with patch.dict(sys.modules, base_session=base, registry=Mock(APPS=[entry])):
            future = load("future_session", HERE / "session.py")
        self.assertIsNone(future.request(NOTES))
        self.assertEqual(future.request(b'{"action":"launch","app":"timer-2"}'), "timer-2")
        app = future.APPS["timer-2"]
        self.assertEqual(app.argv, ["/usr/bin/python3", "-Bu", "/opt/meridian/render.py", "timer-2"])
        self.assertEqual(app.markers, (b"UPDATED",))

    @patch.object(session.os, "killpg")
    def test_cleanup_skips_reaped_pid_and_bounds_stubborn_child(self, kill):
        done = Mock(pid=71, returncode=1)
        done.poll.return_value = 1
        live = Mock(pid=72, returncode=None)
        live.poll.return_value = None

        def wait(timeout):
            if live.wait.call_count == 1:
                raise subprocess.TimeoutExpired("app", timeout)
            live.returncode = -signal.SIGKILL

        live.wait.side_effect = wait
        session.cleanup({"river": session.Child(done), "notes": session.Child(live)})
        self.assertEqual(kill.call_args_list, [call(72, signal.SIGTERM), call(72, signal.SIGKILL)])
        self.assertEqual(live.wait.call_count, 2)


class Supervisor(unittest.TestCase):
    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        self.serial = stack.enter_context(redirect_stdout(io.StringIO()))
        stack.enter_context(patch.object(session, "log"))
        stack.enter_context(patch.dict(session.os.environ, INIT))
        self.kill = stack.enter_context(patch.object(session.os, "killpg"))
        self.spawn = stack.enter_context(patch.object(session.subprocess, "Popen"))
        self.spawn.side_effect = self.process
        self.stream = MagicMock()
        stack.enter_context(patch.object(session, "connect_river",
                                         return_value=("wayland-2", self.stream)))
        self.control = Mock()
        self.control.send.side_effect = len
        peer = MagicMock()
        peer.fileno.return_value = 17
        self.pair = stack.enter_context(patch.object(session.socket, "socketpair",
                                                    return_value=(self.control, peer)))
        self.s = session.Session(ROOT, Mock())
        self.s.boot()

    def process(self, *args, **kwargs):
        child = Mock(pid=100 + self.spawn.call_count, returncode=None)
        child.poll.side_effect = lambda: child.returncode
        child.stdout.closed = False
        child.stdout.close.side_effect = lambda: setattr(child.stdout, "closed", True)
        return child

    def data(self, name, data):
        with patch.object(session.os, "read", return_value=data):
            self.s.read(name, self.s.children[name].process.stdout)
        self.s.progress()

    def exit(self, name, status=0):
        self.s.children[name].process.returncode = status
        self.data(name, b"")

    def send(self, packet):
        self.control.recv.return_value = packet
        self.s.receive()
        self.s.progress()

    def state(self):
        return json.loads(self.control.send.call_args.args[0])

    def mapped(self, name, window, count):
        self.data(name, b"REA")
        self.data(name, b"DY\n")
        self.data("wm", (f"new id={window}\nfocus id={window}\nmanage_finish windows={count}\n"
                         f"map id={window} at=0,0\nrender_finish windows={count}\n").encode())

    def ready(self):
        self.data("wm", BOOT)
        self.mapped("shell", 1, 1)
        self.assertEqual(self.serial.getvalue(), "M10 READY\n")
        self.assertIsNone(self.s.timeout())

    def test_plain_wm_and_private_descriptor_only_for_shell(self):
        self.data("wm", BOOT[:-1])
        self.assertNotIn("shell", self.s.children)
        self.data("wm", b"\n")
        self.assertEqual(self.state(), {"running": [], "notice": ""})
        self.data("shell", b"READY\n")
        self.assertFalse(self.serial.getvalue())
        self.mapped("shell", 1, 1)
        self.send(NOTES)
        river, wm, shell, app = self.spawn.call_args_list
        self.assertIn("-no-xwayland", river.args[0])
        self.assertEqual(wm.args[0], ["/usr/bin/meridian-river"])
        self.assertIs(wm.kwargs["stdin"], self.stream)
        self.assertNotIn("WAYLAND_DISPLAY", wm.kwargs["env"])
        self.pair.assert_called_once_with(session.socket.AF_UNIX, session.socket.SOCK_SEQPACKET)
        self.assertEqual(shell.kwargs["pass_fds"], (17,))
        self.assertEqual(shell.kwargs["env"]["MERIDIAN_FD"], "17")
        self.assertEqual(app.args[0], ["/usr/bin/python3", "-Bu", "/opt/meridian/apps.py", "notes"])
        self.assertEqual(app.kwargs["pass_fds"], ())
        self.assertNotIn("MERIDIAN_FD", app.kwargs["env"])
        for client in (shell, app):
            env = client.kwargs["env"]
            self.assertEqual(env["HOME"], INIT["HOME"])
            self.assertEqual(env["XDG_RUNTIME_DIR"], str(ROOT))
            self.assertEqual(env["XDG_CONFIG_HOME"], str(ROOT))
            self.assertEqual(env["GDK_BACKEND"], "wayland")
            self.assertEqual(env["WAYLAND_DISPLAY"], "wayland-2")
            self.assertEqual(env["NO_AT_BRIDGE"], "1")
            self.assertNotIn("DISPLAY", env)
            self.assertNotIn("WAYLAND_SOCKET", env)
        for process in self.spawn.call_args_list:
            self.assertEqual(process.kwargs["stderr"], subprocess.DEVNULL)

    def test_marker_isolation_and_reap_before_focus(self):
        self.ready()
        self.send(NOTES)
        self.mapped("notes", 2, 2)
        self.data("shell", b"SAVED\nM10 NOTES CLOSED\n")
        self.data("notes", b"M10 READY\nprivate text\n" + b"x" * 500)
        self.data("notes", b"SAVED\nRESTORED\nREADY\nSAVED\n")
        self.exit("notes")
        self.data("wm", b"closed id=2 mapped=true\nrender_finish windows=1\n")
        self.data("wm", b"focus id=1\nmanage_finish windows=1\n")
        self.assertEqual(self.state()["running"], ["notes"])
        self.assertNotIn("CLOSED", self.serial.getvalue())
        self.data("wm", b"render_finish windows=1\n")
        self.assertEqual(self.state()["running"], [])
        self.assertEqual(self.serial.getvalue(), "M10 READY\nM10 NOTES READY\nM10 NOTES RESTORED\n"
                                                 "M10 NOTES SAVED\nM10 NOTES CLOSED\n")
        self.assertIsNone(self.s.timeout())

    def test_crash_after_focus_return_and_relaunch(self):
        self.ready()
        shell = self.s.children["shell"]
        self.send(FILES)
        self.mapped("files", 2, 2)
        self.data("files", b"SAVED\nRESTORED\n")
        self.data("wm", b"closed id=2 mapped=true\nfocus id=1\nmanage_finish windows=1\n"
                        b"render_finish windows=1\n")
        self.assertNotIn("CLOSED", self.serial.getvalue())
        self.exit("files", -signal.SIGSEGV)
        self.assertTrue(self.state()["notice"])
        self.send(FILES)
        self.mapped("files", 3, 2)
        self.assertIs(shell, self.s.children["shell"])
        self.assertEqual(self.serial.getvalue(), "M10 READY\nM10 FILES READY\nM10 FILES RESTORED\n"
                                                 "M10 FILES CLOSED\nM10 FILES READY\n")

    def test_single_instance_serialized_launch_and_shutdown_veto(self):
        self.ready()
        self.send(b'{"action":"launch","app":"terminal"}')
        self.assertEqual(self.state()["running"], [])
        self.send(NOTES)
        first = self.s.children["notes"]
        self.send(NOTES)
        self.send(FILES)
        self.assertIs(self.s.children["notes"], first)
        self.assertNotIn("files", self.s.children)
        self.mapped("notes", 2, 2)
        self.mapped("files", 3, 3)
        self.send(QUIT)
        self.assertEqual(self.state()["running"], ["notes", "files"])
        self.assertFalse(self.s.closing)
        self.kill.assert_not_called()

    def test_tasks_only_forwards_exact_markers_and_waits_for_close(self):
        self.ready()
        self.send(TASKS)
        self.data("tasks", b'{"label":"private"}\nM10 TASKS CLOSED\nREST')
        self.data("tasks", b"ORED\n")
        self.mapped("tasks", 2, 2)
        self.data("tasks", b"UPDATED\n" * 120)
        self.assertEqual(self.serial.getvalue(), "M10 READY\nM10 TASKS RESTORED\nM10 TASKS READY\n")
        self.data("tasks", b"READY\nSAVED private\n" + b"x" * 257)
        self.data("tasks", b"SAVED\nSAVED\nSAV")
        self.data("tasks", b"ED\nCLOSED\n")
        self.exit("tasks")
        self.assertEqual(self.state(), {"running": ["tasks"], "notice": ""})
        self.data("wm", b"closed id=2 mapped=true\nfocus id=1\nmanage_finish windows=1\n"
                        b"render_finish windows=1\n")
        self.assertEqual(self.state(), {"running": [], "notice": ""})
        self.assertEqual(self.serial.getvalue(), "M10 READY\nM10 TASKS RESTORED\n"
                         "M10 TASKS READY\nM10 TASKS SAVED\nM10 TASKS SAVED\nM10 TASKS CLOSED\n")
        self.send(QUIT)
        self.assertTrue(self.s.closing)

    def test_shared_renderer_commands_and_markers_are_per_child(self):
        self.ready()
        for name, packet, window in (("convert", CONVERT, 2), ("tally", TALLY, 3),
                                     ("tasks", TASKS, 4)):
            self.send(packet)
            client = self.spawn.call_args
            self.assertEqual(client.args[0], ["/usr/bin/python3", "-Bu",
                                              "/opt/meridian/render.py", name])
            self.assertEqual(client.kwargs["pass_fds"], ())
            self.assertEqual(client.kwargs["env"]["HOME"], "/home/meridian")
            self.assertNotIn("MERIDIAN_FD", client.kwargs["env"])
            self.assertEqual(client.kwargs["stdin"], subprocess.DEVNULL)
            self.assertEqual(client.kwargs["stdout"], subprocess.PIPE)
            self.assertEqual(client.kwargs["stderr"], subprocess.DEVNULL)
            self.assertTrue(client.kwargs["start_new_session"])
            before = self.serial.getvalue()
            if name == "convert":
                self.data(name, b"UPDATED\nRESTORED\nSAVED\n")
            else:
                self.data(name, b"RESTORED\n")
                before += f"M10 {name.upper()} RESTORED\n"
            self.data(name, b"READY\nUPDATED\n")
            self.assertEqual(self.serial.getvalue(), before)
            self.mapped(name, window, window)
            self.data(name, b'{"value":"private"}\nM10 NOTES SAVED\nCLOSED\nREADY\n'
                            b'SAVED\nUPDATED private\nUPDATED\r\n' + b"x" * 257)
            self.data(name, b"UPDATED\nUPD")
            self.data(name, b"ATED\n")
        self.data("shell", b"UPDATED\n")
        self.data("convert", b"UPD")
        self.data("tally", b"ATED\nUPDATED\nSAV")
        self.data("tasks", b"ED\nUPDATED\n")
        self.data("tally", b"ED\n")
        self.data("convert", b"ATED\n")
        self.assertEqual(self.serial.getvalue(),
                         "M10 READY\nM10 CONVERT READY\nM10 CONVERT UPDATED\nM10 CONVERT UPDATED\n"
                         "M10 TALLY RESTORED\nM10 TALLY READY\nM10 TALLY SAVED\n"
                         "M10 TASKS RESTORED\nM10 TASKS READY\nM10 TASKS SAVED\n"
                         "M10 TALLY SAVED\nM10 CONVERT UPDATED\n")

    def test_panel_launches_and_markers_follow_catalog(self):
        self.ready()
        for entry in session.CATALOG:
            if entry["kind"] != "panel":
                continue
            name = entry["id"]
            before = self.serial.getvalue()
            self.send(json.dumps(dict(action="launch", app=name)).encode())
            self.assertEqual(self.spawn.call_args.args[0],
                             ["/usr/bin/python3", "-Bu", "/opt/meridian/render.py", name])
            self.assertEqual(self.state()["running"], [name])
            self.data(name, b"UPDATED\nREADY\nUPDATED\nRESTORED\nSAVED\n")
            self.assertEqual(self.serial.getvalue(), before)
            window = self.spawn.call_count
            self.mapped(name, window, 2)
            self.data(name, b"RESTORED\nSAVED\nUPDATED\n")
            self.exit(name)
            self.data("wm", (f"closed id={window} mapped=true\nfocus id=1\n"
                             "manage_finish windows=1\nrender_finish windows=1\n").encode())
            prefix = f"M10 {name.upper()} "
            self.assertEqual(self.serial.getvalue(), before + "".join(
                prefix + marker + "\n" for marker in ("READY", "UPDATED", "UPDATED", "CLOSED")))

    def test_split_reserved_in_catalog_order_before_mapping(self):
        self.ready()
        self.send(b'{"action":"launch","app":"split"}')
        self.send(TALLY)
        self.send(CONVERT)
        self.send(QUIT)
        self.assertEqual(self.state()["running"], ["convert", "tally", "split"])
        self.assertFalse(self.s.closing)

    def test_queued_slots_duplicates_and_replacement_after_cleanup(self):
        self.ready()
        self.send(TALLY)
        tally = self.s.children["tally"]
        self.send(CONVERT)
        self.send(CONVERT)
        self.assertEqual(self.state()["notice"], "Already open")
        self.send(NOTES)
        self.assertEqual(self.state(), {"running": ["notes", "convert", "tally"], "notice": ""})
        self.send(FILES)
        self.assertIn("Close an app", self.state()["notice"])
        self.send(QUIT)
        self.assertFalse(self.s.closing)
        self.assertEqual(self.s.queued, ["convert", "notes"])
        self.mapped("tally", 2, 2)
        self.mapped("convert", 3, 3)
        self.mapped("notes", 4, 4)
        self.send(TALLY)
        self.assertIs(self.s.children["tally"], tally)
        self.send(TASKS)
        self.assertNotIn("tasks", self.s.children)
        self.assertFalse(self.s.queued)

        # Switch to Tally, close it, and keep its slot until River retiled.
        self.data("wm", b"focus id=2\nmanage_finish windows=4\nrender_finish windows=4\n")
        self.assertEqual(self.s.windows.focus, tally.window)
        self.exit("tally")
        self.send(FILES)
        self.assertNotIn("files", self.s.children)
        self.assertNotIn("CLOSED", self.serial.getvalue())
        self.data("wm", b"closed id=2 mapped=true\nfocus id=3\nmanage_finish windows=3\n"
                        b"render_finish windows=3\n")
        self.assertTrue(self.serial.getvalue().endswith("M10 TALLY CLOSED\n"))
        self.assertEqual(self.state()["running"], ["notes", "convert"])
        self.send(FILES)
        self.mapped("files", 5, 4)
        self.assertEqual(self.state()["running"], ["notes", "files", "convert"])
        self.assertIsNone(self.s.timeout())

    def test_renderer_crash_releases_slot_only_after_reap_and_allows_shutdown(self):
        self.ready()
        self.send(CONVERT)
        self.mapped("convert", 2, 2)
        self.data("wm", b"closed id=2 mapped=true\nfocus id=1\nmanage_finish windows=1\n"
                        b"render_finish windows=1\n")
        self.data("convert", b"")
        self.send(QUIT)
        self.assertFalse(self.s.closing)
        self.kill.assert_not_called()
        self.s.children["convert"].process.returncode = 1
        self.s.progress()
        self.assertEqual(self.state(), {"running": [], "notice": "Convert stopped unexpectedly"})
        self.assertEqual(self.serial.getvalue(), "M10 READY\nM10 CONVERT READY\nM10 CONVERT CLOSED\n")
        self.send(QUIT)
        self.assertTrue(self.s.closing)

    def test_four_tiles_preserve_launch_order_and_reap_crashed_tasks(self):
        self.ready()
        self.send(NOTES)
        self.send(FILES)
        self.send(TASKS)
        self.send(TASKS)
        self.assertNotIn("files", self.s.children)
        self.assertNotIn("tasks", self.s.children)
        self.mapped("notes", 2, 2)
        self.assertNotIn("tasks", self.s.children)
        self.mapped("files", 3, 3)
        self.mapped("tasks", 4, 4)
        tasks = self.s.children["tasks"]
        self.send(TASKS)
        self.assertIs(self.s.children["tasks"], tasks)
        self.assertEqual(self.state()["running"], ["notes", "files", "tasks"])
        self.data("wm", b"closed id=4 mapped=true\nfocus id=3\nmanage_finish windows=3\n"
                        b"render_finish windows=3\n")
        self.data("tasks", b"")
        self.assertNotIn("CLOSED", self.serial.getvalue())
        tasks.process.returncode = -signal.SIGSEGV
        self.s.progress()
        self.assertEqual(self.state(), {"running": ["notes", "files"],
                                        "notice": "Tasks stopped unexpectedly"})
        self.assertTrue(self.serial.getvalue().endswith("M10 TASKS CLOSED\n"))
        self.send(TASKS)
        self.mapped("tasks", 5, 4)
        self.assertIsNot(self.s.children["tasks"], tasks)
        self.assertEqual(self.s.children["tasks"].window, 5)
        self.assertIsNone(self.s.timeout())

    def test_tasks_alone_blocks_shutdown_until_reaped(self):
        self.ready()
        self.send(TASKS)
        self.send(QUIT)
        self.assertFalse(self.s.closing)
        self.kill.assert_not_called()
        self.exit("tasks", 1)
        self.assertEqual(self.state()["running"], [])
        self.assertEqual(self.serial.getvalue(), "M10 READY\nM10 TASKS CLOSED\n")
        self.send(TASKS)
        self.mapped("tasks", 2, 2)

    def test_failed_spawn_does_not_strand_queued_tasks(self):
        self.ready()
        self.send(NOTES)
        self.send(FILES)
        self.send(TASKS)

        def spawn(argv, **kwargs):
            if argv[-1] == "files":
                raise OSError("private diagnostic")
            return self.process(argv, **kwargs)

        self.spawn.side_effect = spawn
        self.mapped("notes", 2, 2)
        self.assertEqual(self.state(), {"running": ["notes", "tasks"], "notice": ""})
        self.mapped("tasks", 3, 3)
        self.assertIsNone(self.s.timeout())
        self.assertNotIn("private diagnostic", self.serial.getvalue())
        self.assertNotIn("private diagnostic", str(self.control.send.call_args_list))

    def test_slow_shell_gets_latest_state_without_blocking(self):
        self.ready()
        self.control.send.side_effect = BlockingIOError
        self.send(NOTES)
        self.s.events.modify.assert_called_with(self.control, session.READ | session.WRITE, "control")
        self.exit("notes", 1)
        self.control.send.side_effect = len
        self.s.flush()
        self.assertEqual(self.state()["running"], [])
        self.assertTrue(self.state()["notice"])
        self.s.events.modify.assert_called_with(self.control, session.READ, "control")

    def test_no_shell_without_bound_output_and_empty_render(self):
        self.data("wm", BOOT.split(b"\n", 1)[1])
        self.assertNotIn("shell", self.s.children)
        self.s.deadline = -1
        with self.assertRaisesRegex(TimeoutError, "startup"):
            self.s.timeout()

    def test_eof_alone_cannot_release_an_app_slot(self):
        self.ready()
        self.send(NOTES)
        self.data("notes", b"")
        self.assertNotIn("CLOSED", self.serial.getvalue())
        self.assertIsNotNone(self.s.timeout())
        self.s.children["notes"].process.returncode = 1
        self.s.progress()
        self.assertIn("M10 NOTES CLOSED", self.serial.getvalue())

    def test_unmapped_failure_and_hung_startup(self):
        self.ready()
        self.send(NOTES)
        app = self.s.children["notes"]
        app.deadline = -1
        self.assertGreater(self.s.timeout(), 0)
        self.kill.assert_called_once_with(app.process.pid, signal.SIGKILL)
        self.exit("notes", -signal.SIGKILL)
        self.assertEqual(self.state()["running"], [])
        self.assertTrue(self.serial.getvalue().endswith("M10 NOTES CLOSED\n"))
        self.send(NOTES)
        self.mapped("notes", 2, 2)

    def test_only_clean_finished_allows_river_cleanup(self):
        self.ready()
        pid = self.s.children["shell"].process.pid
        self.send(QUIT)
        self.kill.assert_called_once_with(pid, signal.SIGTERM)
        self.control.close.assert_not_called()
        self.assertLessEqual(self.s.timeout(), 10)
        self.exit("shell", -signal.SIGTERM)
        self.data("wm", b"closed id=1 mapped=true\nfocus cleared\nmanage_finish windows=0\n"
                        b"render_finish windows=0\nstop\nfinished\n")
        self.exit("wm")
        self.assertEqual(set(self.s.children), {"river"})

    def test_missing_finished_fails(self):
        self.ready()
        self.send(QUIT)
        with self.assertRaisesRegex(RuntimeError, "finished"):
            self.exit("wm")
