"""Storage and readiness tests for apps.py. Standard library only, no display or GTK."""

import os
from pathlib import Path
import stat
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import MagicMock, Mock, patch

import apps


class DocumentsTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.folder = self.home / "Documents"
        self.note = self.folder / apps.NOTE

    def save(self, text):
        return apps.save_note(self.home, apps.load_note(self.home), text)

    def test_missing_empty_and_multiline(self):
        self.assertEqual(apps.list_files(self.home), ([], False))
        missing = apps.load_note(self.home)
        self.assertIsNone(missing.version)
        self.assertFalse(self.note.exists())
        empty = apps.save_note(self.home, missing, "")
        self.assertIsNotNone(empty.version)
        self.assertEqual(apps.load_note(self.home), empty)
        text = "Dawn — 05:40\n\nMésanges\r\n光"
        saved = apps.save_note(self.home, empty, text)
        self.assertEqual(self.note.read_bytes(), text.encode())
        self.assertEqual(stat.S_IMODE(self.note.stat().st_mode), 0o600)
        self.assertEqual(apps.preview(self.home, apps.NOTE), saved)
        self.assertEqual(apps.save_note(self.home, saved, "next").text, "next")

    def test_listing_and_preview(self):
        self.save("here")
        for name in ("Zulu", "abc", ".hidden"):
            (self.folder / name).write_bytes(name.encode())
        names, limited = apps.list_files(self.home)
        self.assertFalse(limited)
        self.assertEqual(names, [apps.NOTE, "abc", "Zulu"])
        self.assertEqual(apps.preview(self.home, "Zulu").text, "Zulu")
        (self.folder / "Zulu").unlink()
        for name in ("Zulu", "../outside", ".", "..", str(self.note)):
            with self.subTest(name=name), self.assertRaises(apps.Problem):
                apps.preview(self.home, name)

    def test_note_pinned_even_when_scan_limited(self):
        self.folder.mkdir()
        for i in range(apps.MAX_ROWS + 4):
            (self.folder / str(i)).touch()
        self.save("pinned")
        rows, limited = apps.list_files(self.home)
        self.assertTrue(limited)
        self.assertEqual(rows[0], apps.NOTE)
        self.assertLessEqual(len(rows), apps.MAX_ROWS)
        self.assertEqual(len(rows), len(set(rows)))

    def test_byte_limit_binary_and_non_utf8(self):
        exact = "é" * (apps.LIMIT // 2)
        original = self.save(exact)
        self.assertEqual(apps.load_note(self.home).text, exact)
        for text in (exact + "a", "nul\0byte"):
            with self.assertRaises(apps.Problem):
                apps.save_note(self.home, original, text)
            self.assertEqual(apps.load_note(self.home), original)
        for data in (b"x" * (apps.LIMIT + 1), b"\xff", b"x\0y"):
            self.note.write_bytes(data)
            with self.assertRaises(apps.Problem):
                apps.load_note(self.home)
            with self.assertRaises(apps.Problem):
                apps.preview(self.home, apps.NOTE)

    def test_nonregular_and_link_replacements(self):
        baseline = apps.load_note(self.home)
        outside = self.home / "outside"
        outside.write_bytes(b"unchanged")
        for create in (lambda: self.note.symlink_to(outside), self.note.mkdir,
                       lambda: os.mkfifo(self.note)):
            create()
            with self.assertRaises(apps.Problem):
                apps.load_note(self.home)
            with self.assertRaises(apps.Problem):
                apps.save_note(self.home, baseline, "new")
            if self.note.is_dir():
                self.note.rmdir()
            else:
                self.note.unlink()
        self.assertEqual(outside.read_bytes(), b"unchanged")

    def test_documents_redirect(self):
        baseline = apps.load_note(self.home)
        self.folder.rename(self.home / "old")
        self.folder.mkdir()
        with self.assertRaises(apps.Conflict):
            apps.save_note(self.home, baseline, "moved")
        self.folder.rmdir()
        self.folder.symlink_to(self.home / "old")
        with self.assertRaises(OSError):
            apps.load_note(self.home)
        with self.assertRaises(OSError):
            apps.save_note(self.home, baseline, "redirected")
        self.assertEqual(list((self.home / "old").iterdir()), [])

    def test_create_edit_replace_delete_conflicts(self):
        missing = apps.load_note(self.home)
        self.note.write_bytes(b"other")
        with self.assertRaises(apps.Conflict):
            apps.save_note(self.home, missing, "mine")
        for change in ("edit", "replace", "delete"):
            original = apps.load_note(self.home)
            if change == "edit":
                self.note.write_bytes(b"OTHER")
            elif change == "replace":
                replacement = self.folder / "new"
                replacement.write_bytes(self.note.read_bytes())
                replacement.replace(self.note)
            else:
                self.note.unlink()
            with self.assertRaises(apps.Conflict):
                apps.save_note(self.home, original, "mine")
            if change != "delete":
                self.assertEqual(self.note.read_bytes(), b"OTHER")
        self.assertEqual(list(self.folder.iterdir()), [])

    def test_failed_file_sync_preserves_previous_note(self):
        original = self.save("before")
        real_sync = os.fsync

        def sync(fd):
            if stat.S_ISREG(os.fstat(fd).st_mode):
                raise OSError("disk full")
            real_sync(fd)

        with patch.object(os, "fsync", sync), self.assertRaises(OSError):
            apps.save_note(self.home, original, "after")
        self.assertEqual(apps.load_note(self.home), original)
        self.assertEqual(list(self.folder.iterdir()), [self.note])

    def test_external_edit_during_temp_write_wins(self):
        original = self.save("before")
        real_sync = os.fsync

        def sync(fd):
            if stat.S_ISREG(os.fstat(fd).st_mode):
                self.note.write_bytes(b"external")
            real_sync(fd)

        with patch.object(os, "fsync", sync), self.assertRaises(apps.Conflict):
            apps.save_note(self.home, original, "mine")
        self.assertEqual(self.note.read_bytes(), b"external")
        self.assertEqual(list(self.folder.iterdir()), [self.note])

    def test_directory_sync_failure_can_be_retried(self):
        original = self.save("before")
        real_sync = os.fsync
        folder = self.folder.stat()
        seen = []

        def sync(fd):
            info = os.fstat(fd)
            if os.path.samestat(info, folder):
                seen.append("folder")
                self.assertEqual(self.note.read_bytes(), b"after")
                raise OSError("sync error")
            if stat.S_ISREG(info.st_mode):
                seen.append("file")
                self.assertEqual(self.note.read_bytes(), b"before")
            real_sync(fd)

        with patch.object(os, "fsync", sync), self.assertRaises(apps.SyncFailed) as failed:
            apps.save_note(self.home, original, "after")
        self.assertEqual(seen, ["file", "folder"])
        retry = failed.exception.published
        self.assertEqual(apps.load_note(self.home), retry)
        apps.save_note(self.home, retry, "retried")
        self.assertEqual(self.note.read_bytes(), b"retried")


class ShortcutTests(unittest.TestCase):
    def test_desktop_handler_precedes_app_handler_and_tracks_readiness(self):
        gtk, gdk, keys = MagicMock(), Mock(), Mock()
        window = gtk.Window.return_value
        order = []
        window.connect.side_effect = lambda signal, *_: order.append(signal)
        keys.bind.side_effect = lambda *_: order.append("desktop")
        with patch.dict(sys.modules, keys=keys), \
                patch.object(apps, "Gtk", gtk, create=True), \
                patch.object(apps, "Gdk", gdk, create=True), \
                patch.object(apps, "Pango", MagicMock(), create=True), \
                patch.object(apps, "ThreadPoolExecutor"):
            app = apps.Notes.__new__(apps.Notes)
            apps.Window.__init__(app, "Example", "Save", "Ctrl + S")
        keys.bind.assert_called_once()
        bound_window, bound_gdk, ready = keys.bind.call_args.args
        self.assertIs(bound_window, window)
        self.assertIs(bound_gdk, gdk)
        self.assertLess(order.index("desktop"), order.index("key-press-event"))
        self.assertFalse(ready())
        app.ready = True
        self.assertTrue(ready())
        app.closed = True
        self.assertFalse(ready())

    def test_save_refresh_escape_and_text_still_reach_app(self):
        gdk = Mock(KEY_Escape=0xff1b)
        gdk.ModifierType.CONTROL_MASK = 4
        gdk.keyval_to_lower.side_effect = lambda key: key
        with patch.object(apps, "Gdk", gdk, create=True):
            for kind, shortcut in ((apps.Notes, ord("s")), (apps.Files, ord("r"))):
                with self.subTest(app=kind.__name__):
                    app = kind.__new__(kind)
                    app.shortcut = shortcut
                    app.activate = Mock()
                    app.close = Mock(return_value=True)
                    self.assertFalse(app.key(None, Mock(keyval=shortcut, state=0)))
                    app.activate.assert_not_called()
                    self.assertTrue(app.key(None, Mock(keyval=shortcut, state=4)))
                    app.activate.assert_called_once_with()
                    self.assertTrue(app.key(None, Mock(keyval=gdk.KEY_Escape, state=0)))
                    app.close.assert_called_once_with()


class RetryTests(unittest.TestCase):
    def test_retry_reports_ready_once_without_saving(self):
        notes = apps.Notes.__new__(apps.Notes)
        notes.window, notes.action, notes.view, notes.status = Mock(), Mock(), Mock(), Mock()
        notes.window.get_focus.return_value = notes.action
        notes.window.is_active.return_value = False
        notes.closed = notes.ready = notes.loaded = notes.saving = False
        notes.original = notes.pending = None
        notes.run_job = Mock()
        error = apps.Problem("Cannot read note")
        with patch("builtins.print") as report:
            notes.opened(None, error)
            report.assert_not_called()
            notes.action.grab_focus.assert_called_once()
            notes.window.is_active.return_value = True
            notes.check_ready()
            self.assertTrue(notes.ready)
            notes.activate()
            notes.run_job.assert_called_once_with(apps.load_note, notes.opened)
            notes.opened(None, error)
            report.assert_called_once_with("READY", flush=True)
            notes.view.set_editable.assert_not_called()
            self.assertIsNone(notes.original)


if __name__ == "__main__":
    unittest.main()
