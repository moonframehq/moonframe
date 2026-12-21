#!/usr/bin/python3
"""Meridian Tasks. Only the guest UI imports GTK."""

from dataclasses import dataclass
import json
import math
import os
import select
import signal
import socket
import subprocess
import sys
import threading
import time


MAX_ROWS = 24
MAX_TEXT = 120
REQUEST = 1024
REPLY = 32768
READY = b"READY\n"
RESTORED = b"RESTORED\n"
SAVED = b"SAVED\n"


def unique(pairs):
    value = dict(pairs)
    if len(value) != len(pairs):
        raise ValueError("duplicate key")
    return value


def single_line(text, limit):
    return (isinstance(text, str) and bool(text.strip())
            and len(text.encode("utf-8")) <= limit
            and "\0" not in text and text.splitlines() == [text])


@dataclass(frozen=True)
class Row:
    label: str
    done: bool
    action: str


@dataclass(frozen=True)
class View:
    revision: int
    title: str
    summary: str
    rows: tuple[Row, ...]
    add: bool
    clear: bool
    error: str

    @classmethod
    def decode(cls, data, before):
        value = json.loads(data.decode("utf-8"), object_pairs_hook=unique)
        if (not isinstance(value, dict) or value.keys() != cls.__annotations__.keys()
                or type(value["revision"]) is not int or value["title"] != "Tasks"
                or not single_line(value["summary"], 128)
                or type(value["add"]) is not bool or type(value["clear"]) is not bool
                or not isinstance(value["rows"], list) or len(value["rows"]) > MAX_ROWS
                or (value["error"] != "" and not single_line(value["error"], 512))):
            raise ValueError("invalid view")
        rows = []
        for index, item in enumerate(value["rows"], 1):
            if (not isinstance(item, dict) or item.keys() != Row.__annotations__.keys()
                    or not single_line(item["label"], MAX_TEXT)
                    or type(item["done"]) is not bool or item["action"] != f"toggle:{index}"):
                raise ValueError("invalid row")
            rows.append(Row(**item))
        view = cls(**dict(value, rows=tuple(rows)))
        expected = 0 if before is None else before.revision + int(not view.error)
        if view.revision != expected or (before and view.error and view.rows != before.rows):
            raise ValueError("invalid acknowledgement")
        return view

    def allows(self, action):
        if action == "add":
            return self.add and len(self.rows) < MAX_ROWS
        if action == "clear":
            return self.clear and any(row.done for row in self.rows)
        return any(row.action == action for row in self.rows)


class Editor:
    """GTK owns this state. Only a worker reply can advance the view."""

    def __init__(self):
        self.view = self.pending = None
        self.edits = 0
        self.ready = self.failed = False

    def focus(self, mapped, active, focused):
        if self.ready or not (self.view and mapped and active and focused):
            return False
        self.ready = True
        return True

    def allows(self, action):
        return (self.ready and not self.failed and not self.pending
                and self.view.allows(action))

    def begin(self, action, text=""):
        if not self.allows(action):
            return None
        request = dict(revision=self.view.revision, action=action)
        if action == "add":
            if not single_line(text, MAX_TEXT):
                raise ValueError("Enter one line of up to 120 UTF-8 bytes.")
            request["text"] = text
        packet = json.dumps(request, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"
        if len(packet) > REQUEST:
            raise ValueError("Task too long.")
        self.pending = (action, self.edits)
        return packet

    def accept(self, view):
        erase = not view.error and self.pending == ("add", self.edits)
        self.view = view
        self.pending = None
        return erase


def launch_worker(parent):
    # Run in a fresh interpreter, never preexec_fn in a threaded GTK process.
    # Linux tracks the spawning thread. It stays alive through wait().
    import ctypes
    libc = ctypes.CDLL(None)
    if libc.prctl(1, signal.SIGKILL, 0, 0, 0) != 0 or os.getppid() != parent:
        raise SystemExit(1)
    os.environ["HOME"] = "/home/meridian"
    os.execl("/usr/bin/meridian-tasks", "meridian-tasks")


def spawn():
    return subprocess.Popen(
        ["/usr/bin/python3", "-IBS", __file__, "--worker", str(os.getpid())],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0,
    )


def reap(child):
    child.stdin.close()
    child.stdout.close()
    for stop in (None, child.terminate, child.kill):
        if stop:
            stop()
        try:
            child.wait(timeout=0.5)
            return
        except subprocess.TimeoutExpired:
            continue
    child.wait()


def write_packet(fd, packet):
    # Each write fits Linux PIPE_BUF. Never retry a partial record.
    if not select.select([], [fd], [], 1)[1] or os.write(fd, packet) != len(packet):
        raise ConnectionError("pipe stalled")


def read_view(fd, before, startup=None):
    # During startup Escape can abort the read. Once submitted, give an edit
    # a bounded opportunity to commit even if the window has already closed.
    deadline = time.monotonic() + (15 if before is None else 4)
    sources = [fd] if startup is None else [fd, startup]
    line = bytearray()
    while len(line) < REPLY:
        wait = deadline - time.monotonic()
        if wait <= 0:
            raise TimeoutError
        readable = select.select(sources, [], [], wait)[0]
        if startup in readable:
            raise ConnectionAbortedError
        if fd not in readable:
            raise TimeoutError
        chunk = os.read(fd, REPLY - len(line))
        if not chunk:
            raise EOFError
        line.extend(chunk)
        if b"\n" in chunk:
            if not chunk.endswith(b"\n") or chunk.count(b"\n") != 1:
                raise ValueError("extra output")
            return View.decode(line, before)
    raise ValueError("oversized reply")


def exchange(channel, child, deliver):
    reader, writer = child.stdout.fileno(), child.stdin.fileno()
    os.set_blocking(reader, False)
    os.set_blocking(writer, False)
    view = read_view(reader, None, channel)
    if view.rows:
        write_packet(1, RESTORED)
    deliver(view)
    while True:
        # Also observe idle EOF and unsolicited output without a polling timer.
        readable = select.select([reader, channel], [], [])[0]
        if reader in readable:
            raise ConnectionError("unexpected worker output or exit")
        packet = channel.recv(REQUEST + 1)
        if not packet:
            return
        if packet in (READY, SAVED):
            write_packet(1, packet)
            continue
        if len(packet) > REQUEST:
            raise ValueError("oversized request")
        write_packet(writer, packet)
        view = read_view(reader, view)
        deliver(view)


def run_worker(channel, deliver):
    with channel:
        try:
            os.set_blocking(1, False)
            child = spawn()
            try:
                exchange(channel, child, deliver)
            finally:
                reap(child)
        except (OSError, ValueError, RecursionError, EOFError, subprocess.SubprocessError):
            deliver(None)


CSS = b"""
window, #body { background: #f7f5ef; color: #192e39; }
#body { font: 14px "DejaVu Sans"; padding: 18px; }
#brand { color: #126c63; font-weight: bold; font-size: 11px; letter-spacing: 2px; }
#accent { background: #edab49; border-radius: 2px; }
#title { font-size: 28px; font-weight: bold; letter-spacing: -1px; }
#summary, #status { color: #126c63; font-size: 13px; }
#summary { font-weight: bold; }
#hint { color: #546769; font-size: 12px; }
#warning { color: #8d411b; font-size: 13px; font-weight: bold; }
#paper, entry {
    background: #fffefa; color: #192e39;
    border: 1px solid #d7dcd3; border-radius: 10px; box-shadow: none;
}
#paper { padding: 6px; }
#empty-title { color: #192e39; font-size: 19px; font-weight: bold; }
entry { padding: 8px 12px; font-size: 15px; min-width: 0; caret-color: #126c63; }
entry:focus { border-color: #126c63; box-shadow: inset 0 0 0 1px #126c63; }
entry selection { background: #b9e1d6; color: #192e39; }
button {
    background: #e1ebe5; color: #11534d; border: none; border-radius: 8px;
    padding: 7px 12px; min-height: 22px; font-size: 13px; font-weight: bold;
    box-shadow: none; text-shadow: none;
}
button:hover { background: #c7e1d7; }
button#primary { background: #126c63; color: white; padding: 10px 18px; }
button#primary:hover { background: #0d554e; }
button:disabled { opacity: 0.55; }
checkbutton {
    color: #192e39; font-size: 15px; padding: 12px 10px;
    border-radius: 6px; min-height: 24px;
}
checkbutton:hover { background: #f2f3ed; }
checkbutton:checked { color: #546769; }
checkbutton check {
    margin-right: 9px; min-width: 17px; min-height: 17px;
    border-radius: 6px; border: 2px solid #829c96; box-shadow: none;
    background: #fffefa;
}
checkbutton check:checked { background: #126c63; border-color: #126c63; color: white; }
checkbutton:focus, button:focus {
    outline: 2px solid #edab49; outline-offset: -3px;
}
progressbar trough, progressbar progress { min-height: 5px; border: none; border-radius: 3px; }
progressbar trough { background: #dce5df; }
progressbar progress { background: #126c63; }
"""


def label(text, style, wrap=False):
    item = Gtk.Label(label=text, xalign=0)
    item.set_name(style)
    if wrap:
        item.set_line_wrap(True)
        item.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
        item.set_max_width_chars(18)
    return item


def column(spacing):
    return Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=spacing)


def sunrise(area, cr):
    """A small lake vignette in the shell's landscape palette."""
    cr.translate(area.get_allocated_width() / 2, 46)
    cr.set_source_rgb(.88, .93, .90)
    cr.arc(0, 0, 44, 0, math.tau)
    cr.fill_preserve()
    cr.clip()
    cr.set_source_rgb(.93, .67, .29)
    cr.arc(13, -13, 14, 0, math.tau)
    cr.fill()
    cr.set_source_rgb(.31, .55, .51)
    cr.move_to(-45, 8)
    cr.line_to(-19, -19)
    cr.line_to(9, 7)
    cr.line_to(36, -9)
    cr.line_to(48, 12)
    cr.fill()
    cr.set_source_rgb(.07, .42, .39)
    cr.move_to(-46, -9)
    cr.line_to(-4, 12)
    cr.line_to(46, 0)
    cr.line_to(46, 46)
    cr.line_to(-46, 46)
    cr.fill()
    cr.set_source_rgb(.97, .96, .94)
    cr.set_line_width(2)
    cr.set_line_cap(1)
    for x, y, length in ((-14, 17, 33), (-5, 23, 18), (-9, 29, 9)):
        cr.move_to(x, y)
        cr.rel_line_to(length, 0)
        cr.stroke()


def empty_page(title, hint):
    page = column(8)
    page.set_valign(Gtk.Align.CENTER)
    art = Gtk.DrawingArea()
    art.set_size_request(96, 96)
    art.connect("draw", sunrise)
    page.add(art)
    for text, style in ((title, "empty-title"), (hint, "hint")):
        line = label(text, style)
        line.set_xalign(.5)
        page.add(line)
    return page


class TaskRow:
    def __init__(self, row, submit):
        self.button = Gtk.CheckButton()
        self.text = label(row.label, "task", wrap=True)
        self.button.add(self.text)
        self.row = None
        self.update(row)
        self.submit = submit
        self.button.connect("toggled", self.toggled)

    def update(self, row):
        if self.row == row:
            return
        self.row = row
        self.text.set_text(row.label)
        self.button.get_accessible().set_name(row.label)
        attrs = Pango.AttrList()
        if row.done:
            attrs.insert(Pango.attr_strikethrough_new(True))
        self.text.set_attributes(attrs)
        self.button.set_active(row.done)

    def toggled(self, button):
        # The check reflects durable state. Restoring it emits toggled again.
        if button.get_active() != self.row.done:
            button.set_active(self.row.done)
            self.submit(self.row.action)


class Tasks:
    def __init__(self, channel):
        self.channel = channel
        self.editor = Editor()
        self.rows = []
        self.closed = False
        self.closing = False
        self.window = Gtk.Window(title="Tasks")
        self.window.set_decorated(False)
        self.window.set_default_size(580, 610)
        self.window.connect("destroy", self.destroy)
        self.window.connect("delete-event", self.close)
        self.window.connect("key-press-event", self.key)
        self.window.connect("notify::is-active", self.check_ready)
        self.window.connect("map", self.check_ready)
        body = column(14)
        body.set_name("body")
        self.window.add(body)

        header = column(6)
        brand = Gtk.Box(spacing=8)
        accent = Gtk.Box()
        accent.set_name("accent")
        accent.set_size_request(19, 4)
        accent.set_valign(Gtk.Align.CENTER)
        brand.add(accent)
        brand.add(label("MERIDIAN", "brand"))
        header.add(brand)
        titles = Gtk.Box(spacing=8)
        self.title = label("Tasks", "title")
        self.summary = label("", "summary", wrap=True)
        self.summary.set_xalign(1)
        titles.add(self.title)
        titles.pack_end(self.summary, True, True, 0)
        header.add(titles)
        self.progress = Gtk.ProgressBar()
        header.add(self.progress)
        body.add(header)

        composer = Gtk.Box(spacing=8)
        self.entry = Gtk.Entry()
        self.entry.set_width_chars(6)
        # Leave one extra character so an oversized paste cannot turn into
        # a valid, silently truncated submission.
        self.entry.set_max_length(MAX_TEXT + 1)
        self.entry.set_placeholder_text("Add a task…")
        self.entry.get_accessible().set_name("New task")
        self.entry.connect("activate", lambda _: self.submit("add"))
        self.entry.connect("changed", self.changed)
        self.entry.connect("notify::has-focus", self.check_ready)
        composer.pack_start(self.entry, True, True, 0)
        self.add = Gtk.Button(label="Add")
        self.add.set_name("primary")
        self.add.connect("clicked", lambda _: self.submit("add"))
        composer.add(self.add)
        body.add(composer)

        self.paper = Gtk.Stack()
        self.paper.set_name("paper")
        self.paper.add_named(label("Opening tasks…", "hint"), "loading")
        self.paper.add_named(empty_page("A clear day", "Type a task above and press Return."), "empty")
        self.paper.add_named(empty_page("Can’t open tasks", "Check storage and reopen Tasks."), "unavailable")
        self.listing = column(1)
        self.scroll = Gtk.ScrolledWindow()
        self.scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.scroll.add(self.listing)
        self.paper.add_named(self.scroll, "list")
        body.pack_start(self.paper, True, True, 0)

        footer = column(10)
        self.status = label("", "status", wrap=True)
        self.status.set_lines(3)
        self.status.set_ellipsize(Pango.EllipsizeMode.END)
        footer.add(self.status)
        self.clear = Gtk.Button(label="Clear completed")
        self.clear.set_halign(Gtk.Align.START)
        self.clear.connect("clicked", lambda _: self.submit("clear"))
        footer.add(self.clear)
        self.hint = label("Ctrl + D  Toggle first      Esc  Close", "hint")
        footer.add(self.hint)
        body.add(footer)
        self.controls()
        self.window.show_all()
        self.entry.grab_focus()

    def controls(self):
        self.add.set_sensitive(self.editor.allows("add") and bool(self.entry.get_text().strip()))
        self.clear.set_sensitive(self.editor.allows("clear"))

    def check_ready(self, *_):
        if not self.closed and self.editor.focus(
                self.window.get_mapped(), self.window.is_active(), self.entry.has_focus()):
            self.send(READY)
            self.controls()

    def status_text(self, text, warning=False):
        self.status.set_name("warning" if warning else "status")
        self.status.set_text(text)
        self.status.set_tooltip_text(text if warning else None)

    def changed(self, entry):
        self.editor.edits += 1
        self.controls()
        if self.editor.failed or self.editor.pending or not self.editor.view:
            return
        size = len(entry.get_text().encode())
        if size > MAX_TEXT:
            self.status_text(f"{size} / {MAX_TEXT} bytes. Shorten this task.", True)
        elif not self.editor.view.allows("add"):
            self.status_text("List full. Clear completed tasks to add more.")
        else:
            self.status_text(f"{size} / {MAX_TEXT} bytes" if size else "")

    def send(self, packet):
        try:
            if self.channel.send(packet) == len(packet):
                return
        except OSError:
            pass
        self.receive(None)

    def submit(self, action):
        if self.closing:
            return
        try:
            packet = self.editor.begin(action, self.entry.get_text())
        except ValueError as error:
            self.status_text(str(error), True)
            return
        if not packet:
            return
        if action == "add":
            self.entry.grab_focus()
            self.entry.select_region(0, -1)
        elif action == "clear":
            self.entry.grab_focus()
        self.controls()
        self.status_text("Saving…")
        self.send(packet)

    def unavailable(self):
        self.editor.failed = True
        self.listing.set_sensitive(False)
        self.entry.set_editable(False)
        self.entry.set_placeholder_text("Read only")
        self.hint.set_text("Esc  Close")
        if not self.editor.view or not self.editor.view.rows:
            self.paper.set_visible_child_name("unavailable")
            self.summary.set_text("")

    def receive(self, view):
        if self.closed or self.editor.failed:
            return False
        if view is None:
            self.unavailable()
            self.controls()
            if not self.editor.ready:
                # The marker channel is gone. Release the supervisor's
                # startup queue immediately and report a failed launch.
                self.window.destroy()
                return False
            self.closing = False
            self.status_text("Lost connection. Reopen Tasks to check saved changes.", True)
            return False
        first = self.editor.view is None
        if self.editor.accept(view):
            self.entry.set_text("")
        self.title.set_text(view.title)
        self.summary.set_text(view.summary)
        done = sum(row.done for row in view.rows)
        self.progress.set_fraction(done / max(1, len(view.rows)))
        while len(self.rows) > len(view.rows):
            self.rows.pop().button.destroy()
        for index, row in enumerate(view.rows):
            if index < len(self.rows):
                self.rows[index].update(row)
            else:
                item = TaskRow(row, self.submit)
                self.rows.append(item)
                self.listing.add(item.button)
                item.button.show_all()
        self.paper.set_visible_child_name("list" if view.rows else "empty")
        if view.error:
            # Never dismiss a failed save, even if Esc arrived while saving.
            self.closing = False
            if first:
                self.unavailable()
            else:
                self.entry.set_editable(True)
            self.status_text(view.error, True)
        elif not view.allows("add"):
            self.status_text("List full. Clear completed tasks to add more.")
        else:
            self.status_text("" if first else "Saved")
        self.controls()
        if first:
            self.entry.grab_focus()
            self.check_ready()
        elif not view.error:
            # The supervisor may send the next keystroke as soon as it sees
            # SAVED. Publish only after the entry and action state are current.
            self.send(SAVED)
        if self.closing and not self.closed:
            self.window.destroy()
        return False

    def key(self, _, event):
        if event.keyval == Gdk.KEY_Escape:
            return self.close()
        if (event.state & Gdk.ModifierType.CONTROL_MASK
                and Gdk.keyval_to_lower(event.keyval) == Gdk.KEY_d):
            if self.editor.view and self.editor.view.rows:
                self.submit(self.editor.view.rows[0].action)
            return True
        return False

    def close(self, *_):
        # Keep GTK dispatching until the bounded reply or failure, so an
        # immediate Escape cannot overtake a successful acknowledgment.
        if self.editor.pending and not self.editor.failed:
            self.closing = True
            self.entry.set_editable(False)
            self.status_text("Saving before closing…")
        else:
            self.window.destroy()
        return True

    def destroy(self, *_):
        self.closed = True
        Gtk.main_quit()


def main():
    global Gdk, GLib, Gtk, Pango
    os.environ["GDK_BACKEND"] = "wayland"
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    gi.require_foreign("cairo")
    from gi.repository import GLib
    GLib.set_prgname("meridian.tasks")
    from gi.repository import Gdk, Gtk, Pango

    Gtk.init([])
    provider = Gtk.CssProvider()
    provider.load_from_data(CSS)
    Gtk.StyleContext.add_provider_for_screen(
        Gdk.Screen.get_default(), provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    )
    # A nonblocking local packet handoff keeps GTK independent of pipe pressure.
    # Closing our endpoint wakes the non-daemon thread, which owns child cleanup.
    channel, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    with channel:
        channel.setblocking(False)
        window = Tasks(channel)
        threading.Thread(target=run_worker, args=(
            peer, lambda view: GLib.idle_add(window.receive, view),
        )).start()
        Gtk.main()
        if window.editor.failed and not window.editor.ready:
            raise SystemExit(1)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--worker":
        launch_worker(int(sys.argv[2]))
    elif len(sys.argv) == 1:
        main()
    else:
        raise SystemExit(2)
