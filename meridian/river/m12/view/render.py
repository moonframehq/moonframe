#!/usr/bin/python3
"""Shared GTK3 Wayland renderer for Meridian Moonframe scenes."""

import os
import select
import signal
import socket
import subprocess
import sys
import threading
import time


# The isolated -IBS worker cannot import siblings. It only runs launch_worker.
if __name__ != "__main__" or len(sys.argv) == 2:
    from controls import (
        Action, Editor, MAX_CLICKS, MAX_VALUE, READY, REPLY, REQUEST,
        RESTORED, SAVED, STYLES, Scene, UPDATED,
    )


def launch_worker(parent, app_id):
    # Arm the guard before exec. Check the parent again to close the race
    # between process creation and PR_SET_PDEATHSIG.
    import ctypes
    libc = ctypes.CDLL(None)
    if libc.prctl(1, signal.SIGKILL, 0, 0, 0) != 0 or os.getppid() != parent:
        raise SystemExit(1)
    os.environ["HOME"] = "/home/meridian"
    os.execl("/usr/bin/meridian-ui", "meridian-ui", app_id)


def spawn(app_id):
    return subprocess.Popen(
        ["/usr/bin/python3", "-IBS", __file__, "--worker",
         str(os.getpid()), app_id],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        bufsize=0,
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
    # Linux PIPE_BUF is 4096 bytes. A partial record is a protocol failure.
    if not select.select([], [fd], [], 1)[1]:
        raise TimeoutError
    if os.write(fd, packet) != len(packet):
        raise ConnectionError("partial write")


def read_scene(fd, before, channel=None):
    deadline = time.monotonic() + (15 if before is None else 4)
    sources = [fd] if channel is None else [fd, channel]
    line = bytearray()

    while len(line) < REPLY:
        wait = deadline - time.monotonic()
        if wait <= 0:
            raise TimeoutError

        readable = select.select(sources, [], [], wait)[0]
        if channel is not None and channel in readable:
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
            return Scene.decode(line, before)

    raise ValueError("oversized reply")


def exchange(channel, child, deliver):
    reader = child.stdout.fileno()
    writer = child.stdin.fileno()
    os.set_blocking(reader, False)
    os.set_blocking(writer, False)

    scene = read_scene(reader, None, channel)
    deliver(scene)

    while True:
        # Indefinite event-driven wait also observes idle worker EOF.
        readable = select.select([reader, channel], [], [])[0]
        if reader in readable:
            raise ConnectionError("unexpected output or exit")

        packet = channel.recv(REQUEST + 1)
        if not packet:
            return
        if packet in (READY, RESTORED, SAVED, UPDATED):
            write_packet(1, packet)
            continue
        if len(packet) > REQUEST:
            raise ValueError("oversized request")

        write_packet(writer, packet)
        scene = read_scene(reader, scene, channel)
        deliver(scene)


def run_worker(channel, app_id, deliver):
    with channel:
        try:
            os.set_blocking(1, False)
            child = spawn(app_id)
            try:
                exchange(channel, child, deliver)
            finally:
                reap(child)
        except (
            OSError, ValueError, RecursionError, EOFError,
            subprocess.SubprocessError,
        ):
            deliver(None)


CSS = b"""
window, #body, viewport, scrolledwindow {
    background: #f7f5ef;
    color: #192e39;
}
#body {
    font: 14px "DejaVu Sans";
}
#brand {
    color: #126c63;
    font-size: 11px;
    font-weight: bold;
    letter-spacing: 2px;
}
#sun {
    background: #edab49;
    border-radius: 3px;
}
#title {
    font-size: 28px;
    font-weight: bold;
    letter-spacing: -1px;
}
#hint, .muted {
    color: #546769;
    font-size: 13px;
}
.eyebrow {
    color: #126c63;
    font-size: 11px;
    font-weight: bold;
    letter-spacing: 1px;
}
.accent {
    color: #126c63;
    font-weight: bold;
}
.result {
    color: #143d3b;
    font-size: 32px;
    font-weight: bold;
    letter-spacing: -1px;
}
.card {
    background: #fffefa;
    border: 1px solid #d7dcd3;
    border-radius: 14px;
    padding: 14px;
}
.danger, #error {
    color: #983f2c;
    font-weight: bold;
}
separator {
    background: #d6ddd5;
    min-height: 1px;
    min-width: 1px;
}
entry {
    background: #fffefa;
    color: #192e39;
    border: 1px solid #bdcec6;
    border-radius: 9px;
    padding: 9px 10px;
    min-height: 22px;
    min-width: 0;
    font-size: 16px;
    caret-color: #126c63;
    box-shadow: none;
}
entry:focus {
    border-color: #126c63;
    box-shadow: inset 0 0 0 1px #126c63;
}
entry selection {
    background: #b9e1d6;
    color: #192e39;
}
button {
    background: #e1ebe5;
    color: #11534d;
    border: 1px solid transparent;
    border-radius: 9px;
    padding: 9px 12px;
    min-width: 0;
    min-height: 22px;
    font-size: 14px;
    font-weight: bold;
    box-shadow: none;
    text-shadow: none;
}
button:hover {
    background: #c7e1d7;
}
button:active {
    background: #b4d5c9;
}
button.primary {
    background: #126c63;
    color: white;
}
button.primary:hover {
    background: #0d554e;
}
button.primary:active {
    background: #093f3b;
}
button.danger {
    color: #983f2c;
    background: #f5e5db;
}
button.danger:hover {
    background: #eed3c4;
}
button.accent {
    background: #f8e7c5;
    color: #714813;
}
checkbutton {
    color: #192e39;
    background: #fffefa;
    border-radius: 9px;
    padding: 8px 10px;
    min-height: 24px;
}
checkbutton:hover {
    background: #e8f1eb;
}
checkbutton check {
    min-width: 18px;
    min-height: 18px;
    margin-right: 9px;
    border: 1px solid #769d93;
    border-radius: 5px;
    background: #fffefa;
    box-shadow: none;
}
checkbutton check:checked {
    background: #126c63;
    border-color: #126c63;
    color: white;
}
checkbutton:checked label {
    color: #546769;
}
button:focus, checkbutton:focus {
    outline: 2px solid #edab49;
    outline-offset: -4px;
}
button:disabled, entry:disabled, checkbutton:disabled {
    opacity: 0.50;
}
"""


def box(vertical=True, spacing=10):
    orientation = (
        Gtk.Orientation.VERTICAL if vertical else Gtk.Orientation.HORIZONTAL
    )
    return Gtk.Box(orientation=orientation, spacing=spacing)


def label(text="", name=None):
    widget = Gtk.Label(label=text, xalign=0)
    widget.set_line_wrap(True)
    widget.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
    widget.set_width_chars(1)
    widget.set_max_width_chars(48)
    if name:
        widget.set_name(name)
    return widget


def update_entry(entry, text):
    # In particular, never call set_text on an unchanged controlled value.
    # GTK retains its cursor, selection, IM context and native editing state.
    if entry.get_text() == text:
        return

    cursor = entry.get_position()
    selection = entry.get_selection_bounds()
    entry.set_text(text)
    if selection:
        start, end = selection
        if cursor == start:
            start, end = end, start
        entry.select_region(min(start, len(text)), min(end, len(text)))
    else:
        entry.set_position(min(cursor, len(text)))


class Renderer:
    def __init__(self, channel):
        # The isolated -IBS worker must never import sibling modules.
        from keys import bind

        self.channel = channel
        self.editor = Editor()
        self.widgets = {}
        self.props = {}
        self.controls = {}
        self.applying = False
        self.closed = False
        self.failed = False
        self.closing = False
        self.margin = None

        self.window = Gtk.Window()
        self.window.set_decorated(False)
        self.window.set_default_size(540, 570)
        self.window.connect("delete-event", self.request_close)
        self.window.connect("destroy", self.destroy)
        # Desktop commands go straight to supervisor stdout, independently
        # of pending worker requests and their revisioned JSON replies.
        bind(self.window, Gdk, lambda: self.editor.ready and not self.closed)
        self.window.connect("key-press-event", self.key)
        self.window.connect("map", self.check_ready)
        self.window.connect("notify::is-active", self.check_ready)
        self.window.connect("size-allocate", self.resize)

        self.body = box(spacing=16)
        self.body.set_name("body")
        self.window.add(self.body)

        header = box(spacing=5)
        brand = box(False, 8)
        sun = box()
        sun.set_name("sun")
        sun.set_size_request(19, 4)
        sun.set_valign(Gtk.Align.CENTER)
        brand.add(sun)
        wordmark = label("MERIDIAN", "brand")
        wordmark.set_line_wrap(False)
        brand.add(wordmark)
        header.add(brand)
        self.title = label(name="title")
        header.add(self.title)
        self.body.add(header)

        self.scroll = Gtk.ScrolledWindow()
        self.scroll.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        self.content = box(spacing=14)
        self.content.set_valign(Gtk.Align.START)
        self.scroll.add(self.content)
        self.body.pack_start(self.scroll, True, True, 0)

        self.error = label(name="error")
        self.error.set_no_show_all(True)
        self.error.set_lines(3)
        self.error.set_ellipsize(Pango.EllipsizeMode.END)
        self.body.add(self.error)
        self.hint = label("Esc  Close", "hint")
        self.body.add(self.hint)

    def resize(self, _, allocation):
        # Keep content readable in a full-width window without imposing a
        # minimum width on a narrow tiled client.
        margin = max(14, min(28, allocation.width // 21))
        horizontal = max(margin, (allocation.width - 650) // 2)
        if self.margin == (horizontal, margin):
            return
        self.margin = horizontal, margin
        self.body.set_margin_start(horizontal)
        self.body.set_margin_end(horizontal)
        self.body.set_margin_top(margin)
        self.body.set_margin_bottom(margin)

    def make(self, node, parent_kind):
        kind = node["kind"]
        if kind in ("row", "column"):
            return box(kind == "column", 9 if kind == "row" else 12)
        if kind == "text":
            return label()
        if kind == "divider":
            orientation = (
                Gtk.Orientation.VERTICAL if parent_kind == "row"
                else Gtk.Orientation.HORIZONTAL
            )
            return Gtk.Separator(orientation=orientation)

        target = node["target"]
        if kind in ("button", "checkbox"):
            checkbox = kind == "checkbox"
            widget = Gtk.CheckButton() if checkbox else Gtk.Button()
            caption = label()
            if not checkbox:
                caption.set_xalign(.5)
            widget.add(caption)
            widget.connect("toggled" if checkbox else "clicked", self.clicked, target)
        else:
            widget = Gtk.Entry()
            widget.set_width_chars(4)
            widget.set_max_length(MAX_VALUE + 1)
            widget.connect("changed", self.changed, target)
            widget.connect("activate", self.submitted, target)

        widget.connect("notify::has-focus", self.check_ready)
        return widget

    def configure(self, widget, node, old):
        kind = node["kind"]
        style = node["style"]
        context = widget.get_style_context()

        if old is None or old["style"] != style:
            if old and old["style"]:
                context.remove_class(old["style"])
            if style:
                context.add_class(style)

        if kind == "text":
            if old is None or old["text"] != node["text"]:
                widget.set_text(node["text"])
        elif kind in ("button", "checkbox"):
            if old is None or old["label"] != node["label"]:
                widget.get_child().set_text(node["label"])
                widget.get_accessible().set_name(node["label"])
            if kind == "checkbox":
                # GTK toggles before signaling. Reconcile even on rejection,
                # when the scene props are unchanged but GTK has moved.
                checked = node["checked"] ^ (node["target"] in self.toggles)
                if widget.get_active() != checked:
                    widget.set_active(checked)
        elif kind == "input":
            if old is None or old["placeholder"] != node["placeholder"]:
                widget.set_placeholder_text(node["placeholder"])
                widget.get_accessible().set_name(node["placeholder"] or "Input")
            update_entry(widget, self.editor.displayed_value(node["target"]))

        if "target" in node:
            enabled = not (self.editor.scene.read_only or node["disabled"])
            if widget.get_sensitive() != enabled:
                widget.set_sensitive(enabled)

    def reconcile(self, scene):
        self.toggles = set()
        for action in [self.editor.pending, *self.editor.queue]:
            if action and action.kind == "checkbox":
                self.toggles.symmetric_difference_update((action.target,))

        old_widgets = self.widgets
        old_props = self.props
        self.widgets = {}
        self.props = {}
        self.controls = {}
        focused = self.window.get_focus()
        previous_focus = None

        def visit(parent, children, path, parent_kind):
            nonlocal previous_focus
            for position, node in enumerate(children):
                kind = node["kind"]
                location = path + (position,)
                key = (
                    ("control", kind, node["target"])
                    if "target" in node
                    else ("layout", kind, parent_kind, location)
                )
                widget = old_widgets.get(key)
                old = old_props.get(key)
                if widget is None:
                    widget = self.make(node, parent_kind)

                self.widgets[key] = widget
                self.props[key] = node
                if "target" in node:
                    self.controls[node["target"]] = widget
                    if widget == focused:
                        previous_focus = widget

                expand = parent_kind == "row" and kind != "divider"
                owner = widget.get_parent()
                if owner != parent:
                    if owner is not None:
                        owner.remove(widget)
                    parent.pack_start(widget, expand, True, 0)

                if parent.child_get_property(widget, "position") != position:
                    parent.reorder_child(widget, position)

                self.configure(widget, node, old)
                if kind in ("row", "column"):
                    visit(widget, node["children"], location, kind)

        visit(self.content, scene.children, (), "column")

        # All surviving controls have already moved to their new parents.
        for key, widget in old_widgets.items():
            if key not in self.widgets and widget.get_parent() is not None:
                widget.destroy()

        self.content.show_all()
        if previous_focus is not None and previous_focus.get_sensitive():
            if self.window.get_focus() != previous_focus:
                if isinstance(previous_focus, Gtk.Entry):
                    previous_focus.grab_focus_without_selecting()
                else:
                    previous_focus.grab_focus()
        elif not self.window.get_focus() or not self.window.get_focus().get_sensitive():
            self.initial_focus()

    def initial_focus(self):
        target = self.editor.scene.initial_focus()
        if target is not None:
            self.controls[target].grab_focus()

    def check_ready(self, *_):
        if self.closed or self.failed or self.applying or not self.editor.scene:
            return
        target = self.editor.scene.initial_focus()
        focused = (
            self.controls[target].has_focus()
            if target is not None else self.window.is_active()
        )
        if self.editor.focus(
            self.window.get_mapped(), self.window.is_active(), focused,
        ):
            if self.editor.scene.state == "restored":
                self.send(RESTORED)
            self.send(READY)

    def status(self, message):
        if self.error.get_text() == message:
            return
        self.error.set_text(message)
        self.error.set_tooltip_text(message or None)
        self.error.set_visible(bool(message))

    def send(self, packet):
        if self.closed or self.failed:
            return
        try:
            if self.channel.send(packet) == len(packet):
                return
        except OSError:
            pass
        self.disconnect()

    def refresh_status(self):
        if self.failed:
            self.status("Connection lost. Recent changes may not be saved. Esc to close.")
        elif self.editor.scene.read_only:
            self.status("Read-only. Saved data is unavailable. Editing is disabled.")
        elif self.editor.drafts:
            self.status(self.editor.warning or "Use one line of up to 256 UTF-8 bytes.")
        else:
            self.status(self.editor.warning)

        if self.closing:
            hint = "Waiting for changes before closing…"
        elif self.editor.first_checkbox() and not self.failed:
            hint = "Ctrl+D  Toggle first     Esc  Close"
        else:
            hint = "Esc  Close"
        if self.hint.get_text() != hint:
            self.hint.set_text(hint)

    def flush(self):
        packet = self.editor.next_packet()
        if packet is not None:
            self.send(packet)
        self.refresh_status()

    def interactive(self, widget, target):
        return (
            not (self.applying or self.closed or self.failed or self.closing)
            and self.controls.get(target) == widget
        )

    def changed(self, widget, target):
        if self.interactive(widget, target):
            self.editor.change(target, widget.get_text())
            self.flush()

    def submitted(self, widget, target):
        if not self.interactive(widget, target):
            return
        if self.editor.submit(target):
            # Type the next draft immediately, even while the last edit of
            # this submission is still making its round trip.
            self.applying = True
            try:
                update_entry(widget, "")
            finally:
                self.applying = False
        self.flush()

    def clicked(self, widget, target):
        if self.applying or self.controls.get(target) != widget:
            return
        if not self.interactive(widget, target) or not self.editor.click(target):
            if self.editor.scene.targets[target]["kind"] == "checkbox":
                self.applying = True
                try:
                    widget.set_active(not widget.get_active())
                finally:
                    self.applying = False
            self.refresh_status()
            return
        self.flush()

    def receive(self, scene):
        if self.closed or self.failed:
            return False
        if scene is None:
            self.disconnect()
            return False

        first = self.editor.scene is None
        self.applying = True
        try:
            updated = self.editor.accept(scene)
            # Check the next snapshot before projecting any optimistic state.
            packet = self.editor.next_packet()
            if self.closing and (scene.error or self.editor.warning):
                self.closing = False
                self.content.set_sensitive(True)
            if self.title.get_text() != scene.title:
                self.window.set_title(scene.title)
                self.title.set_text(scene.title)
            self.reconcile(scene)
            if first:
                self.window.show_all()
                self.initial_focus()
            self.refresh_status()
        finally:
            self.applying = False

        self.check_ready()
        if updated:
            self.send(SAVED if scene.state == "saved" else UPDATED)
        if packet is not None:
            self.send(packet)
        if self.closing and not self.editor.busy:
            self.window.destroy()
        return False

    def request_close(self, *_):
        if not self.failed and self.editor.busy:
            self.closing = True
            self.content.set_sensitive(False)
            self.refresh_status()
        else:
            self.window.destroy()
        return True

    def key(self, _, event):
        if event.keyval == Gdk.KEY_Escape:
            return self.request_close()
        if (
            event.keyval == Gdk.KEY_d
            and event.state & Gtk.accelerator_get_default_mod_mask()
            == Gdk.ModifierType.CONTROL_MASK
            and not (self.closing or self.failed)
        ):
            target = self.editor.first_checkbox()
            if target:
                self.controls[target].clicked()
                return True
        # GTK handles Space, Tab, editing, selection and pointer activation.
        return False

    def disconnect(self):
        if not self.closed and not self.failed:
            self.failed = True
            self.closing = False
            if self.editor.scene is None:
                self.window.destroy()
            else:
                self.content.set_sensitive(False)
                self.refresh_status()

    def destroy(self, *_):
        if not self.closed:
            self.closed = True
            Gtk.main_quit()


def main(app_id):
    global Gdk, GLib, Gtk, Pango
    os.environ["GDK_BACKEND"] = "wayland"
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import GLib
    GLib.set_prgname("meridian." + app_id)
    from gi.repository import Gdk, Gtk, Pango

    Gtk.init([])
    provider = Gtk.CssProvider()
    provider.load_from_data(CSS)
    Gtk.StyleContext.add_provider_for_screen(
        Gdk.Screen.get_default(),
        provider,
        Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION,
    )

    channel, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    with channel:
        channel.setblocking(False)
        renderer = Renderer(channel)
        threading.Thread(
            target=run_worker,
            args=(
                peer,
                app_id,
                lambda scene: GLib.idle_add(renderer.receive, scene),
            ),
        ).start()
        Gtk.main()
        if renderer.failed:
            raise SystemExit(1)


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--worker":
        launch_worker(int(sys.argv[2]), sys.argv[3])
    elif len(sys.argv) == 2:
        main(sys.argv[1])
    else:
        raise SystemExit(2)
