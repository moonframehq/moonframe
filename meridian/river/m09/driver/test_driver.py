"""Host-only verification with synthetic serial and QMP plus M09 scanouts."""

import io
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, call, patch
import zlib

import boot


BLUE = bytes.fromhex("204080")
GREEN = bytes.fromhex("207050")
PAIR = (BLUE * 640 + GREEN * 640) * 720
HEADER = b"P6\n1280 720\n255\n"


def screenshot(name):
    """Read the single IDAT, unfiltered RGB layout emitted by boot.png."""
    path = Path(__file__).resolve().parents[1] / "screenshots" / f"{name}.png"
    data = path.read_bytes()
    rows = zlib.decompress(data[41:41 + int.from_bytes(data[33:37], "big")])
    if len(rows) != 3841 * 720 or any(rows[::3841]):
        raise ValueError(f"expected unfiltered 1280x720 RGB in {path}")
    return b"".join(rows[i + 1:i + 3841] for i in range(0, len(rows), 3841))


def through_row(before, after, end):
    offset = end * 3840
    return after[:offset] + before[offset:]


class SerialTests(unittest.TestCase):
    def setUp(self):
        self.process = Mock()
        self.process.poll.return_value = None
        self.log = Mock()
        self.guest = boot.Guest(self.process, self.log, float("inf"))

    def test_split_marker_and_final_unterminated_failure(self):
        self.log.read.side_effect = [b"kernel M09 READY\nM09 RE", b"ADY\r\nM09 FA", b"IL seatd"]
        self.guest.poll("boot")
        self.assertFalse(self.guest.seen)
        self.guest.poll("boot")
        self.assertIn("READY", self.guest.seen)
        self.process.poll.return_value = 0
        with self.assertRaisesRegex(RuntimeError, "M09 FAIL seatd"):
            self.guest.wait_exit()

    def test_premature_input_cannot_satisfy_later_wait(self):
        self.log.read.return_value = b"M09 READY\nM09 INPUT\n"
        with self.assertRaisesRegex(RuntimeError, "unexpected M09 INPUT"):
            self.guest.wait("READY")

    def test_only_exact_lf_or_crlf_lines_advance_each_stage(self):
        for name in ("READY", "INPUT", "POWEROFF"):
            self.guest.expected = name
            line = f"M09 {name}".encode()
            malformed = [b"prefix " + line, b" " + line, line + b" extra\r",
                         line + b" ", line + b"\r\r", line.replace(b" ", b"\t")]
            self.log.read.side_effect = [b"\n".join([*malformed, line + b"\r"]), b"\n"]
            self.guest.poll(name)
            self.assertNotIn(name, self.guest.seen)
            self.guest.poll(name)
            self.assertIn(name, self.guest.seen)

    def test_unterminated_poweroff_is_not_success_at_eof(self):
        self.log.read.side_effect = [b"M09 READY\n", b"M09 INPUT\n", b"M09 POWEROFF"]
        self.guest.wait("READY")
        self.guest.expected = "INPUT"
        self.guest.wait("INPUT")
        self.guest.expected = "POWEROFF"
        self.process.poll.return_value = 0
        with self.assertRaisesRegex(RuntimeError, "exited"):
            self.guest.wait_exit()
        self.assertNotIn("POWEROFF", self.guest.seen)

    def test_repeated_or_out_of_order_markers(self):
        for stages, unexpected in [
            ([], "INPUT"), ([], "POWEROFF"),
            (["READY"], "READY"), (["READY"], "POWEROFF"),
            (["READY", "INPUT"], "INPUT"), (["READY", "INPUT"], "POWEROFF"),
            (["READY", "INPUT", "POWEROFF"], "POWEROFF"),
        ]:
            with self.subTest(stages=stages, unexpected=unexpected):
                guest = boot.Guest(self.process, self.log, float("inf"))
                for name in stages:
                    guest.expected = name
                    self.log.read.return_value = f"M09 {name}\n".encode()
                    guest.poll(name)
                self.log.read.return_value = f"M09 {unexpected}\n".encode()
                with self.assertRaisesRegex(RuntimeError, f"unexpected M09 {unexpected}"):
                    guest.poll("between commands")

    def test_early_fragment_cannot_cross_return(self):
        self.log.read.side_effect = [b"M09 READY\nM09 I", b"N", b"", b"PUT\n"]
        self.guest.wait("READY")
        self.guest.poll("typing")
        self.guest.poll("sending Return")
        self.guest.expected = "INPUT"
        with self.assertRaisesRegex(RuntimeError, "unexpected M09 INPUT"):
            self.guest.poll("receiving reply")

    def test_input_is_armed_only_after_return_is_sent(self):
        self.log.read.return_value = b"M09 READY\n"
        self.guest.wait("READY")
        self.log.read.return_value = b""
        stream = Mock()
        stream.readline.side_effect = [b'{"QMP":{}}\n', b'{"return":{}}\n', b'{"return":{}}\n']
        monitor = boot.Monitor(stream, self.guest)

        def on_flush():
            self.assertIsNone(self.guest.expected)
            self.log.read.return_value = b"M09 INPUT\n"

        stream.flush.side_effect = on_flush
        with patch.object(boot.time, "sleep"):
            monitor.type_line("", "INPUT")
        self.assertIn("INPUT", self.guest.seen)

    def test_interactive_allows_manual_sequence_but_reports_failures(self):
        self.guest.deadline = None
        self.log.read.side_effect = [b"M09 INPUT\nM09 INPUT\n", b"M09 FAIL session\r\n"]
        self.guest.poll("manual")
        with self.assertRaisesRegex(RuntimeError, "M09 FAIL session"):
            self.guest.poll("manual")

    def test_clean_exit_still_requires_poweroff(self):
        self.process.poll.return_value = 0
        self.log.read.return_value = b""
        with self.assertRaisesRegex(RuntimeError, "exited"):
            self.guest.wait_exit()

    def test_nonzero_exit_after_poweroff(self):
        self.log.read.side_effect = [b"M09 READY\n", b"M09 INPUT\n", b"M09 POWEROFF\n"]
        self.guest.wait("READY")
        self.guest.expected = "INPUT"
        self.guest.wait("INPUT")
        self.process.poll.return_value = 1
        self.guest.expected = "POWEROFF"
        with self.assertRaisesRegex(RuntimeError, "status 1"):
            self.guest.wait_exit()
        self.assertIn("POWEROFF", self.guest.seen)

    def test_deadline(self):
        self.log.read.return_value = b""
        self.guest.deadline = -1
        with self.assertRaisesRegex(TimeoutError, "READY"):
            self.guest.wait("READY")


class DisplayTests(unittest.TestCase):
    def test_console_requires_both_echo_and_separate_new_reply(self):
        ready, response = screenshot("ready"), screenshot("input")
        self.assertTrue(boot.visible_change(ready, response))
        echo = through_row(ready, response, 336)
        reply = through_row(response, ready, 336)
        self.assertFalse(boot.visible_change(ready, echo))
        self.assertFalse(boot.visible_change(ready, reply))
        self.assertFalse(boot.visible_change(reply, response))
        self.assertFalse(boot.visible_change(ready, through_row(ready, response, 342)))

    def test_wrong_pane_caret_banner_and_solid_repaint_do_not_count(self):
        ready, response = screenshot("ready"), screenshot("input")
        workspace = bytearray(ready)
        for y in range(310, 362):
            start = y * 3840
            workspace[start:start + 1920] = response[start + 1920:start + 3840]
        self.assertFalse(boot.visible_change(ready, workspace))
        for left, top, width, height in [(690, 310, 13, 26), (672, 80, 112, 1),
                                         (664, 310, 280, 52)]:
            with self.subTest(left=left, top=top):
                frame = bytearray(ready)
                for y in range(top, top + height):
                    start = y * 3840 + left * 3
                    frame[start:start + width * 3] = b"\xff" * (width * 3)
                self.assertFalse(boot.visible_change(ready, frame))

    def test_reject_invalid_frames(self):
        for data in (b"P3\n", b"P6\n800 600\n", HEADER + PAIR[:-1], HEADER + PAIR + b"x"):
            path = Mock()
            path.open.return_value = io.BytesIO(data)
            with self.assertRaises(ValueError):
                boot.read_frame(path)

    def test_first_frame_rejects_a_one_channel_difference_at_each_sample(self):
        for x in (320, 960):
            for y in (360, 540):
                frame = bytearray(PAIR)
                frame[(1280 * y + x) * 3] ^= 1
                with self.subTest(x=x, y=y), patch.object(boot, "read_frame", return_value=frame):
                    with patch.object(boot.time, "monotonic", side_effect=[0, 21]):
                        with self.assertRaisesRegex(TimeoutError, "unexpected colors"):
                            boot.Monitor.capture(Mock(), Mock(), None)

    def test_unchanged_screen_times_out_and_preserves_last_dump(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "input.png"
            dump = output.with_suffix(".ppm")
            dump.write_bytes(HEADER + PAIR)
            with patch.object(boot.time, "monotonic", side_effect=[0, 21]):
                with self.assertRaisesRegex(TimeoutError, "no visible response"):
                    boot.Monitor.capture(Mock(), output, PAIR)
            self.assertTrue(dump.exists())
            self.assertFalse(output.exists())


class DriverTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.images = Path(directory.name)
        for name in ("Image", "initramfs.gz"):
            (self.images / name).touch()
        self.evidence = self.images / "new evidence"
        # All run() calls below use a fake child, even on regression paths.
        popen = patch.object(boot.subprocess, "Popen")
        self.launch = popen.start()
        self.addCleanup(popen.stop)
        self.process = self.launch.return_value
        self.process.poll.return_value = None

    def serial(self, line):
        with (self.evidence / "serial.log").open("ab") as log:
            log.write(line + b"\r\n")

    def test_private_headless_defaults(self):
        args = boot.command(self.images, "/tmp/private/qmp", "hvf", False)
        for option, value in [
            ("-accel", "hvf"), ("-cpu", "host"), ("-display", "none"), ("-nic", "none"),
            ("-qmp", "unix:/tmp/private/qmp,server=on,wait=off"),
            ("-append", "console=ttyAMA0 rdinit=/init meridian.lab=1 panic=1"),
        ]:
            self.assertEqual(args[args.index(option) + 1], value)
        self.assertIn("-nodefaults", args)
        self.assertIn("-no-reboot", args)
        self.assertEqual([args[i + 1] for i, arg in enumerate(args) if arg == "-device"], [
            "virtio-gpu-pci,xres=1280,yres=720", "virtio-keyboard-pci", "virtio-tablet-pci",
        ])

    def test_refuse_existing_directory(self):
        self.evidence.mkdir()
        with self.assertRaises(FileExistsError):
            boot.run(self.images, self.evidence, "hvf", False)
        self.launch.assert_not_called()

    @patch.object(boot, "verify")
    def test_interactive_tcg_skips_verification(self, verify):
        self.process.poll.return_value = 0
        boot.run(self.images, self.evidence, "tcg", True)
        verify.assert_not_called()
        args = self.launch.call_args[0][0]
        self.assertEqual(args[args.index("-cpu") + 1], "cortex-a72")
        self.assertEqual(args[args.index("-display") + 1], "default")
        self.assertIn("meridian.interactive=1", args[args.index("-append") + 1])

    @patch.object(boot.socket, "socket")
    @patch.object(boot.time, "sleep")
    def test_verification_sequence(self, sleep, socket_factory):
        sock = socket_factory.return_value.__enter__.return_value
        stream = sock.makefile.return_value.__enter__.return_value
        replies = iter([b'{"QMP":{}}\n', b'{"event":"RESUME"}\n'])
        stream.readline.side_effect = lambda: next(replies, b'{"return":{}}\n')
        ready, response = screenshot("ready"), screenshot("input")
        echo = through_row(ready, response, 336)
        frames = iter([b"P6\n800 600\n", HEADER + GREEN * (1280 * 720),
                       HEADER + ready, HEADER + ready, HEADER + echo, HEADER + response])
        requests = []
        keys = []
        markers = iter([b"M09 INPUT", b"M09 POWEROFF"])

        def handle(data):
            request = json.loads(data)
            name, args = request["execute"], request["arguments"]
            requests.append(name)
            if name == "screendump":
                self.assertEqual(args["format"], "ppm")
                self.assertIn(args["filename"], ("ready.ppm", "input.ppm"))
                (self.evidence / args["filename"]).write_bytes(next(frames))
            elif name == "input-send-event":
                key = args["events"][0]["data"]["key"]["data"]
                self.assertEqual(args["events"], [
                    {"type": "key", "data": {"down": state, "key": {"type": "qcode", "data": key}}}
                    for state in (True, False)
                ])
                keys.append(key)
                if key == "ret":
                    marker = next(markers)
                    self.serial(marker)
                    if marker == b"M09 POWEROFF":
                        self.process.poll.return_value = 0

        stream.write.side_effect = handle
        self.serial_on_launch(b"M09 READY")
        # Bound a broken wait even with sleep mocked out.
        with patch.object(boot.time, "monotonic", side_effect=iter(range(500))):
            boot.run(self.images, self.evidence, "tcg", False)
        self.assertEqual(requests[0], "qmp_capabilities")
        self.assertEqual(keys, [*"meridian", "ret", *"quit", "ret"])
        self.process.terminate.assert_not_called()
        for name, expected in [("ready", ready), ("input", response)]:
            data = (self.evidence / f"{name}.png").read_bytes()
            self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
            self.assertEqual(struct.unpack(">II", data[16:24]), (1280, 720))
            self.assertEqual(data[37:41], b"IDAT")
            rows = zlib.decompress(data[41:41 + int.from_bytes(data[33:37], "big")])
            self.assertEqual(rows, b"".join(b"\0" + expected[i:i + 3840]
                                            for i in range(0, len(expected), 3840)))

    def serial_on_launch(self, line):
        def launch(*args, **kwargs):
            self.serial(line)
            return self.process

        self.launch.side_effect = launch

    def test_failure_reaps_stuck_child_and_retains_logs(self):
        self.serial_on_launch(b"M09 FAIL no display")
        self.process.wait.side_effect = [subprocess.TimeoutExpired("qemu", 3), -9]
        with self.assertRaisesRegex(RuntimeError, "M09 FAIL no display"):
            boot.run(self.images, self.evidence, "hvf", False)
        self.process.terminate.assert_called_once_with()
        self.process.kill.assert_called_once_with()
        self.assertEqual(self.process.wait.call_args_list, [call(timeout=3), call()])
        self.assertIn(b"M09 FAIL", (self.evidence / "serial.log").read_bytes())
        self.assertTrue((self.evidence / "qemu.log").exists())


if __name__ == "__main__":
    unittest.main()
