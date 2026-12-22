#!/usr/bin/python3
"""Meridian M10 desktop apps. Importing the storage helpers doesn't load GTK."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from dataclasses import dataclass
import fcntl
from itertools import islice
import os
from pathlib import Path
import secrets
import stat
import sys
import unicodedata


NOTE = "Field notes.txt"
LIMIT = 64 * 1024
MAX_ROWS = 128
DIRECTORY = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW


class Problem(Exception):
    """A message safe to show without disclosing paths or document text."""


class Conflict(Problem):
    def __init__(self):
        super().__init__("Changed on disk. Copy your edits before discarding and reopening.")


class SyncFailed(Problem):
    def __init__(self, published):
        super().__init__("Written but not synced. Save again before closing.")
        self.published = published


@dataclass(frozen=True)
class Document:
    folder_id: tuple
    version: tuple | None
    text: str


@contextmanager
def documents(home, create=False, saving=False):
    parent = os.open(home, DIRECTORY)
    try:
        if create:
            try:
                os.mkdir("Documents", 0o700, dir_fd=parent)
            except FileExistsError:
                pass
        folder = os.open("Documents", DIRECTORY, dir_fd=parent)
        try:
            if saving:
                # Persist the directory entry too, including a newly made Documents.
                os.fsync(parent)
                fcntl.flock(folder, fcntl.LOCK_EX | fcntl.LOCK_NB)
            yield folder
        finally:
            os.close(folder)
    finally:
        os.close(parent)


def identity(folder):
    info = os.fstat(folder)
    return info.st_dev, info.st_ino


def version(info):
    return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)


def inspect_file(folder, name):
    if not name or "/" in name or name in (".", ".."):
        raise Problem("Choose a file in Documents.")
    try:
        info = os.stat(name, dir_fd=folder, follow_symlinks=False)
    except FileNotFoundError:
        return None
    if not stat.S_ISREG(info.st_mode):
        raise Problem("Only regular files can be opened. Links are skipped.")
    if info.st_size > LIMIT:
        raise Problem("This file exceeds the 64 KiB limit.")
    return version(info)


def read_at(folder, name):
    expected = inspect_file(folder, name)
    if expected is None:
        return Document(identity(folder), None, "")
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_NOCTTY
    fd = os.open(name, flags, dir_fd=folder)
    with os.fdopen(fd, "rb") as source:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or version(info) != expected:
            raise Conflict()
        data = source.read(LIMIT + 1)
        if len(data) > LIMIT or version(os.fstat(fd)) != expected:
            raise Conflict()
    if inspect_file(folder, name) != expected:
        raise Conflict()
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise Problem("Only UTF-8 text can be opened.") from None
    if "\0" in text:
        raise Problem("Binary files cannot be opened.")
    return Document(identity(folder), expected, text)


def load_note(home):
    with documents(home, create=True) as folder:
        return read_at(folder, NOTE)


def preview(home, name):
    with documents(home) as folder:
        doc = read_at(folder, name)
        if doc.version is None:
            raise Problem("This file is gone. Refresh the list.")
        return doc


def save_note(home, original, text):
    data = text.encode("utf-8")
    if len(data) > LIMIT or b"\0" in data:
        raise Problem("Save up to 64 KiB of plain text without NUL characters.")
    with documents(home, saving=True) as folder:
        if identity(folder) != original.folder_id:
            raise Conflict()
        tmp = ".meridian-" + secrets.token_hex(16)
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                     0o600, dir_fd=folder)
        pending = True
        try:
            with os.fdopen(fd, "wb") as out:
                out.write(data)
                out.flush()
                os.fsync(fd)
                # Compare again after potentially slow writes. Never follow a new link.
                with documents(home) as current:
                    if identity(current) != original.folder_id or read_at(current, NOTE) != original:
                        raise Conflict()
                if original.version is None:
                    # Atomic create-if-absent, even against a non-cooperating creator.
                    try:
                        os.link(tmp, NOTE, src_dir_fd=folder, dst_dir_fd=folder,
                                follow_symlinks=False)
                    except FileExistsError:
                        raise Conflict() from None
                    os.unlink(tmp, dir_fd=folder)
                else:
                    os.replace(tmp, NOTE, src_dir_fd=folder, dst_dir_fd=folder)
                pending = False
                published = Document(original.folder_id, version(os.fstat(fd)), text)
            try:
                os.fsync(folder)
            except OSError as error:
                raise SyncFailed(published) from error
            return published
        finally:
            if pending:
                os.unlink(tmp, dir_fd=folder)


def list_files(home):
    # Pin the note independently of directory order, even in a very large folder.
    with documents(home, create=True) as folder, os.scandir(folder) as entries:
        names = [entry.name for entry in islice(entries, MAX_ROWS + 1)]
        try:
            os.stat(NOTE, dir_fd=folder, follow_symlinks=False)
            pinned = [NOTE]
        except FileNotFoundError:
            pinned = []
        visible = [n for n in names[:MAX_ROWS] if not n.startswith(".") and n != NOTE]
        rows = pinned + sorted(visible, key=str.casefold)
        return rows[:MAX_ROWS], len(names) > MAX_ROWS or len(rows) > MAX_ROWS


def display_name(name):
    # GTK strings must be valid UTF-8. Keep the original filename for openat.
    return "".join("�" if unicodedata.category(c).startswith("C") else c for c in name)


CSS = b"""
window, #body { background: #f7f5ef; color: #192e39; }
#body { font: 14px "DejaVu Sans"; padding: 22px; }
#brand { color: #126c63; font-weight: bold; font-size: 11px; letter-spacing: 2px; }
#title { font-size: 28px; font-weight: bold; letter-spacing: -1px; }
#accent { background: #edab49; border-radius: 2px; }
#hint, #count { color: #546769; font-size: 12px; }
#caption { color: #126c63; font-size: 12px; font-weight: bold; }
#status { color: #126c63; font-size: 13px; }
#warning { color: #8d411b; font-size: 13px; font-weight: bold; }
#page, #catalogue, #confirm {
    background: #fffefa; border: 1px solid #d7dcd3; border-radius: 10px;
}
#page { padding: 7px; }
#pagebar { padding: 8px 10px 13px; border-bottom: 1px solid #e4e7de; }
#catalogue { padding: 5px; }
#confirm { padding: 12px; background: #fff2d9; border-color: #edab49; }
textview, textview text, list { background-color: #fffefa; color: #192e39; }
textview { font-size: 16px; caret-color: #126c63; }
textview text selection { background: #b9e1d6; color: #192e39; }
row { padding: 9px 12px; border-radius: 6px; }
row:hover { background: #f2f3ed; }
row:selected { background: #d7ebe4; color: #10554f; font-weight: bold; }
row:focus, button:focus { outline-color: #edab49; outline-offset: -3px; }
button {
    background-image: none; background-color: #e1ebe5; color: #11534d;
    border: none; border-radius: 7px; padding: 7px 12px; min-height: 22px;
    font-size: 13px; font-weight: bold; box-shadow: none; text-shadow: none;
}
button:hover { background-color: #c7e1d7; }
button#primary { background-color: #126c63; color: white; }
button#primary:hover { background-color: #0d554e; }
button#discard { background-color: #ffe2be; color: #863f20; }
button#discard:hover { background-color: #ffd59e; }
button:disabled { opacity: 0.55; }
"""


def column(spacing=0, name=None):
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=spacing)
    if name:
        box.set_name(name)
    return box


def label(text, style, shorten=False):
    item = Gtk.Label(label=text, xalign=0)
    item.set_name(style)
    if shorten:
        item.set_ellipsize(Pango.EllipsizeMode.MIDDLE)
        item.set_width_chars(1)
    return item


def button(title, action, style=None):
    item = Gtk.Button(label=title)
    if style:
        item.set_name(style)
    item.connect("clicked", lambda _: action())
    return item


def scroll(widget):
    area = Gtk.ScrolledWindow()
    area.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
    area.add(widget)
    return area


class Window:
    def __init__(self, title, action, hint):
        # Storage helpers are also imported by the supervisor without GTK.
        from keys import bind

        self.pool = ThreadPoolExecutor(max_workers=1)
        self.pending = None
        self.closed = self.ready = self.loaded = False
        self.window = Gtk.Window(title=title)
        self.window.set_decorated(False)
        self.window.set_default_size(580, 610)
        self.window.connect("destroy", self.destroy)
        self.window.connect("delete-event", lambda *_: self.close())
        bind(self.window, Gdk, lambda: self.ready and not self.closed)
        self.window.connect("key-press-event", self.key)
        self.window.connect("notify::is-active", self.check_ready)
        self.window.connect("focus-in-event", self.focus_changed)
        self.window.connect("set-focus", self.focus_changed)
        self.body = column(16, "body")
        self.window.add(self.body)

        header = Gtk.Box(spacing=10)
        titles = column(5)
        brand = Gtk.Box(spacing=8)
        accent = Gtk.Box()
        accent.set_name("accent")
        accent.set_size_request(19, 4)
        accent.set_valign(Gtk.Align.CENTER)
        brand.add(accent)
        brand.add(label("MERIDIAN", "brand"))
        titles.add(brand)
        titles.add(label(title, "title"))
        header.pack_start(titles, True, True, 0)
        self.action = button(action, self.activate, "primary")
        self.action.set_valign(Gtk.Align.CENTER)
        header.add(self.action)
        self.body.add(header)

        self.content = column(12)
        self.body.pack_start(self.content, True, True, 0)
        footer = column(7)
        self.status = label("Opening Documents…", "status")
        self.status.set_line_wrap(True)
        self.status.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
        self.status.set_max_width_chars(32)
        footer.add(self.status)
        footer.add(label(hint + "      Esc  Close", "hint"))
        self.body.add(footer)

    def page(self, caption):
        panel = column(0, "page")
        bar = Gtk.Box(spacing=10)
        bar.set_name("pagebar")
        self.caption = label(caption, "caption", shorten=True)
        self.count = label("", "count")
        bar.pack_start(self.caption, True, True, 0)
        bar.add(self.count)
        panel.add(bar)
        self.view = Gtk.TextView()
        self.view.set_editable(False)
        self.view.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
        self.view.set_left_margin(10)
        self.view.set_right_margin(10)
        self.view.set_top_margin(14)
        self.view.set_bottom_margin(14)
        self.view.set_pixels_below_lines(5)
        self.buffer = self.view.get_buffer()
        panel.pack_start(scroll(self.view), True, True, 0)
        self.content.pack_start(panel, True, True, 0)

    def status_text(self, message, warning=False):
        self.status.set_name("warning" if warning else "status")
        self.status.set_text(message)

    def run_job(self, work, done, *args):
        # Only Files supersedes pending requests. Stale results never update GTK.
        if self.pending:
            self.pending.cancel()
        self.pending = self.pool.submit(lambda: work(Path.home(), *args))
        self.pending.add_done_callback(lambda job: GLib.idle_add(self.finish, job, done))

    def finish(self, job, done):
        if self.closed or job is not self.pending:
            return False
        self.pending = None
        error = job.exception()
        if error and not isinstance(error, Problem):
            error = Problem("Cannot access Documents. Check the folder and permissions.")
        done(None if error else job.result(), error)
        return False

    def focus_changed(self, *_):
        if not self.ready:
            GLib.idle_add(self.check_ready)

    def check_ready(self, *_):
        if self.closed or self.ready:
            return False
        widget = self.window.get_focus()
        if (self.loaded and self.window.get_mapped()
                and self.window.is_active() and widget and widget.has_focus()):
            self.ready = True
            print("READY", flush=True)
        return False

    def key(self, _, event):
        if event.keyval == Gdk.KEY_Escape:
            return self.close()
        if event.state & Gdk.ModifierType.CONTROL_MASK:
            if Gdk.keyval_to_lower(event.keyval) == self.shortcut:
                self.activate()
                return True
        return False

    def close(self):
        self.window.destroy()
        return True

    def destroy(self, *_):
        self.closed = True
        self.pool.shutdown(wait=False, cancel_futures=True)
        Gtk.main_quit()


class Notes(Window):
    def __init__(self):
        super().__init__("Field Notes", "Save", "Ctrl + S  Save")
        self.shortcut = Gdk.KEY_s
        self.original = None
        self.dirty = self.saving = self.close_after_save = False
        self.revision = 0
        self.page("Documents   /   " + NOTE)
        self.window.connect("size-allocate", self.resize_caption)
        self.view.connect("notify::has-focus", self.check_ready)
        self.action.connect("notify::has-focus", self.check_ready)
        self.confirm = column(10, "confirm")
        self.confirm.add(label("Save changes before closing?", "warning"))
        actions = Gtk.Box(spacing=6)
        self.cancel = button("Cancel", self.cancel_close)
        actions.pack_start(self.cancel, True, True, 0)
        actions.pack_start(button("Discard", self.discard, "discard"), True, True, 0)
        actions.pack_start(button("Save", self.activate, "primary"), True, True, 0)
        self.confirm.add(actions)
        self.confirm.show_all()
        self.confirm.set_no_show_all(True)
        self.confirm.hide()
        self.content.add(self.confirm)
        self.window.show_all()
        self.load()

    def resize_caption(self, _, allocation):
        # A fourth tile leaves room for the filename but not the full path.
        caption = NOTE if allocation.width < 380 else "Documents   /   " + NOTE
        if self.caption.get_text() != caption:
            self.caption.set_text(caption)

    def load(self):
        self.loaded = False
        self.action.set_sensitive(False)
        self.status_text("Opening Documents…")
        self.run_job(load_note, self.opened)

    def opened(self, doc, error):
        self.action.set_sensitive(True)
        if error:
            # The retry screen is usable. Release the session's launch
            # queue while keeping the editor read-only until a load succeeds.
            self.action.set_label("Retry")
            self.status_text(str(error), True)
            self.loaded = True
            self.action.grab_focus()
            self.check_ready()
            return
        self.original = doc
        self.action.set_label("Save")
        self.buffer.set_text(doc.text)
        self.buffer.place_cursor(self.buffer.get_end_iter())
        self.view.scroll_mark_onscreen(self.buffer.get_insert())
        self.buffer.connect("changed", self.changed)
        self.buffer.connect("insert-text", self.limit_insert)
        self.update_count()
        self.view.set_editable(True)
        self.status_text("New note" if doc.version is None else "Opened from Documents")
        if doc.text:
            print("RESTORED", flush=True)
        self.loaded = True
        self.view.grab_focus()
        self.check_ready()

    def check_ready(self, *_):
        if self.loaded and (self.original is None or self.view.has_focus()):
            return super().check_ready()
        return False

    def limit_insert(self, buffer, location, text, length):
        # Bound the editable buffer, including a single large paste. The exact
        # UTF-8 byte limit is enforced on the worker before any write.
        if length > LIMIT or buffer.get_char_count() + len(text) > LIMIT:
            buffer.stop_emission_by_name("insert-text")
            self.status_text("Insertion too large. Notes can hold up to 64 KiB.", True)

    def update_count(self):
        lines = self.buffer.get_line_count()
        self.count.set_text(f"{lines:,} line" + ("" if lines == 1 else "s"))

    def changed(self, *_):
        self.revision += 1
        if not self.dirty:
            self.status_text("Unsaved changes", True)
        self.dirty = True
        self.update_count()

    def activate(self):
        if self.pending or self.saving:
            return
        if self.original is None:
            self.load()
            return
        self.close_after_save = self.confirm.get_visible()
        self.confirm.hide()
        self.saving = True
        self.action.set_sensitive(False)
        self.status_text("Saving…")
        self.saved_revision = self.revision
        text = self.buffer.get_text(*self.buffer.get_bounds(), True)
        self.run_job(save_note, self.saved, self.original, text)
        if not self.close_after_save:
            self.view.grab_focus()

    def saved(self, doc, error):
        self.saving = False
        self.action.set_sensitive(True)
        self.view.set_editable(True)
        self.view.grab_focus()
        if error:
            if isinstance(error, SyncFailed):
                self.original = error.published
                self.dirty = True
            self.close_after_save = False
            self.status_text(str(error), True)
            return
        self.original = doc
        self.dirty = self.revision != self.saved_revision
        self.status_text("Unsaved changes" if self.dirty else "Saved to Documents", self.dirty)
        print("SAVED", flush=True)
        if self.close_after_save:
            self.close_after_save = False
            self.close()

    def cancel_close(self):
        self.confirm.hide()
        self.view.set_editable(True)
        self.view.grab_focus()

    def discard(self):
        if not self.saving and self.confirm.get_visible():
            self.window.destroy()

    def close(self):
        if self.saving:
            self.close_after_save = True
        elif self.confirm.get_visible():
            self.cancel_close()
        elif self.dirty:
            self.view.set_editable(False)
            self.confirm.show()
            self.cancel.grab_focus()
        else:
            self.window.destroy()
        return True


class Files(Window):
    def __init__(self):
        super().__init__("Files", "Refresh", "Ctrl + R  Refresh")
        self.shortcut = Gdk.KEY_r
        self.rebuilding = False
        self.limited = False
        self.content.add(label("HOME    /    DOCUMENTS", "caption"))
        self.rows = Gtk.ListBox()
        self.rows.set_selection_mode(Gtk.SelectionMode.BROWSE)
        self.rows.connect("row-selected", self.selected)
        self.empty = label("Reading Documents…", "hint")
        self.empty.set_xalign(0.5)
        self.empty.show()
        self.rows.set_placeholder(self.empty)
        catalogue = scroll(self.rows)
        catalogue.set_name("catalogue")
        catalogue.set_min_content_height(140)
        self.content.add(catalogue)
        self.page("Preview")
        self.view.set_cursor_visible(False)
        self.window.show_all()
        self.activate()

    def activate(self):
        self.action.set_sensitive(False)
        self.rebuilding = True
        self.empty.set_text("Reading Documents…")
        self.rows.set_sensitive(False)
        self.reset_preview()
        self.status_text("Reading Documents…")
        self.run_job(list_files, self.listed)

    def reset_preview(self):
        self.caption.set_text("Preview")
        self.count.set_text("")
        self.buffer.set_text("")

    def listed(self, listing, error):
        for row in self.rows.get_children():
            if isinstance(row, Gtk.ListBoxRow):
                row.destroy()
        self.action.set_sensitive(True)
        self.rows.set_sensitive(True)
        names, self.limited = listing if listing else ([], False)
        for name in names:
            row = Gtk.ListBoxRow()
            row.filename = name
            line = Gtk.Box(spacing=10)
            icon = "text-x-generic-symbolic" if name == NOTE else "document-open-symbolic"
            line.add(Gtk.Image.new_from_icon_name(icon, Gtk.IconSize.MENU))
            line.pack_start(label(display_name(name), "filename", shorten=True), True, True, 0)
            row.add(line)
            self.rows.add(row)
        self.rows.show_all()
        first = self.rows.get_row_at_index(0)
        if first:
            self.rows.select_row(first)
            first.grab_focus()
            self.rebuilding = False
            self.selected(self.rows, first)
        else:
            self.rebuilding = False
            self.empty.set_text("Folder unavailable" if error else "No visible files")
            self.action.grab_focus()
            if error:
                self.status_text(str(error), True)
            elif self.limited:
                self.status_text("No visible files in the first 128 entries.")
            else:
                self.status_text("No files yet. Save a note, then refresh.")
            self.loaded = True
            self.check_ready()

    def selected(self, rows, row):
        if self.rebuilding or not row or self.closed:
            return
        self.reset_preview()
        self.caption.set_text(display_name(row.filename))
        self.status_text("Loading preview…")
        self.run_job(preview, lambda doc, error: self.show_preview(row.filename, doc, error),
                     row.filename)

    def show_preview(self, name, doc, error):
        if error:
            self.status_text(str(error), True)
        else:
            self.buffer.set_text(doc.text)
            self.buffer.place_cursor(self.buffer.get_start_iter())
            self.view.scroll_mark_onscreen(self.buffer.get_insert())
            self.count.set_text(f"{doc.version[2]:,} B")
            detail = "Read-only preview" if doc.text else "Empty file"
            if self.limited:
                detail += "   ·   List limited to 128 entries"
            self.status_text(detail)
            if name == NOTE and doc.text:
                print("RESTORED", flush=True)
        self.loaded = True
        self.check_ready()


def main():
    global Gdk, GLib, Gtk, Pango
    if sys.argv[1:] not in (["notes"], ["files"]):
        raise SystemExit("usage: apps.py notes|files")
    mode = sys.argv[1]
    os.environ["GDK_BACKEND"] = "wayland"
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import GLib
    GLib.set_prgname("meridian." + mode)
    from gi.repository import Gdk, Gtk, Pango

    Gtk.init([])
    provider = Gtk.CssProvider()
    provider.load_from_data(CSS)
    Gtk.StyleContext.add_provider_for_screen(
        Gdk.Screen.get_default(), provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    )
    if mode == "notes":
        Notes()
    else:
        Files()
    Gtk.main()


if __name__ == "__main__":
    main()
