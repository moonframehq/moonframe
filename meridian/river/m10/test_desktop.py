"""Host-side tests. No GTK, QEMU or real disks needed."""

from io import BytesIO
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

import desktop


class Disks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.home = self.root / "private"
        self.home.mkdir(mode=0o700)
        self.path = self.home / "home.raw"

    def fixture(self, path):
        with path.open("xb") as file:
            file.truncate(64 * 1024 * 1024)
            file.seek(1080)
            file.write(b"\x53\xef")
            file.seek(1144)
            file.write(b"MeridianHome")
        path.chmod(0o600)

    def test_exclusive_and_persistent(self):
        self.fixture(self.path)
        with desktop.disk(self.root, self.home) as fd:
            os.pwrite(fd, b"hello", 5000)
            with self.assertRaises(BlockingIOError), desktop.disk(self.root, self.home):
                self.fail("opened a busy disk")
        with desktop.disk(self.root, self.home) as fd:
            self.assertEqual(os.pread(fd, 5, 5000), b"hello")

    def test_copy_preserves_template(self):
        self.home.rmdir()
        template = self.root / "home-template.raw"
        self.fixture(template)
        with desktop.disk(self.root, self.home) as fd:
            os.pwrite(fd, b"x", 5000)
        with template.open("rb") as src:
            self.assertEqual(os.pread(src.fileno(), 1, 5000), b"\x00")

    def test_missing_disk_never_recreated(self):
        self.fixture(self.root / "home-template.raw")
        with self.assertRaises(FileNotFoundError), desktop.disk(self.root, self.home):
            self.fail("reinitialized")
        self.assertFalse(self.path.exists())

    def test_reject_aliases(self):
        other = self.root / "other"
        self.fixture(other)
        self.path.symlink_to(other)
        with self.assertRaises(OSError), desktop.disk(self.root, self.home):
            self.fail("followed symlink")
        self.path.unlink()
        os.link(other, self.path)
        with self.assertRaises(ValueError), desktop.disk(self.root, self.home):
            self.fail("allowed hardlink")

    def test_bad_label_and_modes(self):
        self.fixture(self.path)
        self.home.chmod(0o755)
        with self.assertRaises(ValueError), desktop.disk(self.root, self.home):
            self.fail("public folder")
        self.home.chmod(0o700)
        self.path.chmod(0o644)
        with self.assertRaises(ValueError), desktop.disk(self.root, self.home):
            self.fail("public file")
        self.path.chmod(0o600)
        with self.path.open("r+b") as file:
            os.pwrite(file.fileno(), b"Other", 1144)
        with self.assertRaises(ValueError), desktop.disk(self.root, self.home):
            self.fail("wrong label")

    def test_qemu_uses_passed_descriptor_only(self):
        for interactive in (False, True):
            cmd = desktop.command(self.root, "/tmp/qmp", "tcg", interactive, 42)
            self.assertEqual(cmd[cmd.index("-nic") + 1], "none")
            self.assertIn("fd=42,set=1", cmd)
            block = json.loads(cmd[cmd.index("-blockdev") + 1])
            self.assertEqual(block["driver"], "raw")
            self.assertEqual(block["file"]["filename"], "/dev/fdset/1")
            flags = cmd[cmd.index("-append") + 1].split()
            self.assertIn("quiet", flags)
            self.assertEqual("meridian.verify=1" in flags, not interactive)


class Proof(unittest.TestCase):
    def guest(self, *chunks):
        log = Mock()
        log.read.side_effect = chunks
        return desktop.Desktop(Mock(poll=Mock(return_value=None)), log, float("inf"))

    def test_split_ordered_and_complete(self):
        guest = self.guest(b"boot\nM10 HOM", b"E\r\nM10 READY\n", b"M10 VERIFIED\nM09 POWEROFF\n")
        guest.poll("startup")
        self.assertEqual(guest.expected[0], "M10 HOME")
        guest.poll("startup")
        self.assertFalse(guest.expected)
        guest.expected = ["M10 VERIFIED", "M09 POWEROFF"]
        guest.process.poll.return_value = 0
        self.assertTrue(guest.poll("exit"))

    def test_premature_partial_marker(self):
        guest = self.guest(b"M10 HOME\nM10 READY\nM10 NO", b"TES READY\n")
        guest.poll("startup")
        guest.expected = ["M10 NOTES READY"]
        with self.assertRaises(RuntimeError):
            guest.poll("notes")

    def test_reject_wrong_sequence(self):
        for line in (b"M10 READY", b"M10 HOME extras", b"M10 HOME\nM10 HOME",
                     b"M09 FAIL startup", b"M09 POWEROFF"):
            with self.subTest(line=line), self.assertRaises(RuntimeError):
                self.guest(line + b"\n").poll("startup")

    def test_partial_poweroff_and_crash(self):
        for status, line in ((0, b"M09 POWEROFF"), (1, b"M09 POWEROFF\n")):
            guest = desktop.Desktop(Mock(poll=Mock(return_value=status)), BytesIO(line), 123)
            guest.expected = ["M09 POWEROFF"]
            with self.assertRaises(RuntimeError):
                guest.poll("exit")

    def test_no_empty_capture(self):
        rgb = bytes(desktop.boot.STRIDE * desktop.boot.HEIGHT)
        self.assertFalse(desktop.visible(rgb, "desktop"))
        self.assertFalse(desktop.visible(rgb, "saved"))
