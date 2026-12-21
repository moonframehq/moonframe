#!/usr/bin/python3
"""Shared GTK3 Wayland renderer for Meridian Moonframe scenes."""

from dataclasses import dataclass
import json
import os
import select
import signal
import socket
import subprocess
import sys
import threading
import time


REQUEST = 4096
REPLY = 65536
MAX_VALUE = 256
MAX_TARGET = 128
MAX_NODES = 128
MAX_DEPTH = 8
MAX_CLICKS = 32

READY = b"READY\n"
UPDATED = b"UPDATED\n"

STYLES = {
    # keep-sorted start
    "",
    "accent",
    "card",
    "danger",
    "eyebrow",
    "muted",
    "primary",
    "result",
    # keep-sorted end
}

FIELDS = {
    # keep-sorted start
    "button": {"label", "disabled", "target"},
    "column": {"children"},
    "divider": set(),
    "input": {"value", "placeholder", "disabled", "focus", "target"},
    "row": {"children"},
    "text": {"text"},
    # keep-sorted end
}


def unique(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate key")
    return result


def string(value, limit=REPLY, line=False):
    return (
        isinstance(value, str)
        and "\0" not in value
        and len(value.encode("utf-8")) <= limit
        and (not line or ("\n" not in value and "\r" not in value))
    )


@dataclass(frozen=True)
class Scene:
    revision: int
    title: str
    children: list
    error: str
    targets: dict

    @classmethod
    def decode(cls, data, before=None):
        if not data.endswith(b"\n") or len(data) > REPLY:
            raise ValueError("invalid frame")

        root = json.loads(data.decode("utf-8"), object_pairs_hook=unique)
        if (
            not isinstance(root, dict)
            or root.keys() != {"revision", "title", "children", "error"}
            or type(root["revision"]) is not int
            or not string(root["title"], line=True)
            or not string(root["error"], line=True)
        ):
            raise ValueError("invalid scene")

        revision = root["revision"]
        if before is None:
            if revision != 0 or root["error"]:
                raise ValueError("invalid initial scene")
        elif root["error"]:
            if (
                revision != before.revision
                or root["title"] != before.title
                or root["children"] != before.children
            ):
                raise ValueError("invalid rejection")
        elif revision != before.revision + 1:
            raise ValueError("invalid revision")

        targets = {}
        count = 0

        def visit(children, depth):
            nonlocal count
            if not isinstance(children, list):
                raise ValueError("invalid children")

            for node in children:
                count += 1
                if count > MAX_NODES or depth > MAX_DEPTH:
                    raise ValueError("scene limit")

                if not isinstance(node, dict):
                    raise ValueError("invalid node")

                kind = node.get("kind")
                style = node.get("style")
                if (
                    not isinstance(kind, str)
                    or kind not in FIELDS
                    or not isinstance(style, str)
                    or style not in STYLES
                    or node.keys() != FIELDS[kind] | {"kind", "style"}
                ):
                    raise ValueError("invalid node fields")

                if kind in ("row", "column"):
                    visit(node["children"], depth + 1)
                elif kind == "text":
                    if not string(node["text"]):
                        raise ValueError("invalid text")
                elif kind in ("button", "input"):
                    target = node["target"]
                    if (
                        not string(target, MAX_TARGET)
                        or target in targets
                        or type(node["disabled"]) is not bool
                    ):
                        raise ValueError("invalid target")

                    targets[target] = node
                    if kind == "button":
                        if not string(node["label"]):
                            raise ValueError("invalid label")
                    elif (
                        not string(node["value"], MAX_VALUE, line=True)
                        or not string(node["placeholder"], line=True)
                        or type(node["focus"]) is not bool
                    ):
                        raise ValueError("invalid input")

        visit(root["children"], 1)
        return cls(**root, targets=targets)

    def initial_focus(self):
        enabled = [
            node for node in self.targets.values() if not node["disabled"]
        ]
        for node in enabled:
            if node["kind"] == "input" and node["focus"]:
                return node["target"]
        for node in enabled:
            if node["kind"] == "button":
                return node["target"]
        return enabled[0]["target"] if enabled else None


@dataclass(frozen=True)
class Action:
    target: str
    event: str
    value: str = ""
    label: str = ""
    style: str = ""

    def allowed(self, scene):
        node = scene.targets.get(self.target)
        if not node or node["disabled"]:
            return False
        if self.event == "change":
            return node["kind"] == "input"
        return (
            self.event == "click"
            and node["kind"] == "button"
            and node["label"] == self.label
            and node["style"] == self.style
        )

    def encode(self, revision):
        request = dict(revision=revision, target=self.target, event=self.event)
        if self.event == "change":
            if not string(self.value, MAX_VALUE, line=True):
                raise ValueError("invalid edit")
            request["value"] = self.value
        packet = json.dumps(
            request, ensure_ascii=False, separators=(",", ":")
        ).encode("utf-8") + b"\n"
        if len(packet) > REQUEST:
            raise ValueError("oversized request")
        return packet


class Editor:
    """Owned exclusively by GTK. Worker replies advance the authoritative scene."""

    def __init__(self):
        self.scene = None
        self.pending = None
        self.queue = []
        self.drafts = {}
        self.ready = False

    def focus(self, mapped, active, focused):
        if self.ready or not self.scene or not (mapped and active and focused):
            return False
        self.ready = True
        return True

    def change(self, target, value):
        if not self.ready:
            return False
        action = Action(target, "change", value)
        if not action.allowed(self.scene):
            return False

        # A temporary over-limit paste stays editable. Never silently truncate
        # it into a different valid request.
        if not string(value, MAX_VALUE, line=True):
            self.drafts[target] = value
            self.queue = [
                item for item in self.queue
                if item.event != "click" and item.target != target
            ]
            return False

        self.drafts.pop(target, None)

        # Edits in a single uninterrupted batch are controlled snapshots.
        # A click is an ordering boundary and must see preceding changes.
        for index in range(len(self.queue) - 1, -1, -1):
            item = self.queue[index]
            if item.event == "click":
                break
            if item.target == target:
                self.queue.pop(index)
                break

        self.queue.append(action)
        return True

    def click(self, target):
        if not self.ready or self.drafts:
            return False
        node = self.scene.targets.get(target)
        if not node or node["kind"] != "button" or node["disabled"]:
            return False
        if sum(item.event == "click" for item in self.queue) >= MAX_CLICKS:
            return False

        self.queue.append(Action(
            target, "click", label=node["label"], style=node["style"],
        ))
        return True

    def next_packet(self):
        if self.pending or not self.ready:
            return None
        while self.queue:
            action = self.queue.pop(0)
            if not action.allowed(self.scene):
                continue
            packet = action.encode(self.scene.revision)
            self.pending = action
            return packet
        return None

    def accept(self, scene):
        first = self.scene is None
        if not first and self.pending is None:
            raise ValueError("unsolicited reply")

        previous = self.pending
        self.pending = None
        self.scene = scene

        if scene.error:
            # A rejected predecessor invalidates dependent clicks. Preserve
            # later edits so a correcting keystroke can still be dispatched.
            self.queue = [item for item in self.queue if item.event == "change"]
            if previous and previous.event == "change":
                if not any(item.target == previous.target for item in self.queue):
                    self.drafts.setdefault(previous.target, previous.value)

        self.queue = [item for item in self.queue if item.allowed(scene)]
        self.drafts = {
            target: value for target, value in self.drafts.items()
            if Action(target, "change").allowed(scene)
        }
        return not first and not scene.error

    def displayed_value(self, target):
        if target in self.drafts:
            return self.drafts[target]
        for item in reversed(self.queue):
            if item.event == "change" and item.target == target:
                return item.value
        if (
            self.pending
            and self.pending.event == "change"
            and self.pending.target == target
        ):
            return self.pending.value
        return self.scene.targets[target]["value"]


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
        if packet in (READY, UPDATED):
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
button:focus {
    outline: 2px solid #edab49;
    outline-offset: -4px;
}
button:disabled, entry:disabled {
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
        self.channel = channel
        self.editor = Editor()
        self.widgets = {}
        self.props = {}
        self.controls = {}
        self.applying = False
        self.closed = False
        self.failed = False
        self.margin = None

        self.window = Gtk.Window()
        self.window.set_decorated(False)
        self.window.set_default_size(540, 570)
        self.window.connect("destroy", self.destroy)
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
        self.body.add(label("Esc  Close", "hint"))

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
        if kind == "button":
            widget = Gtk.Button()
            caption = label()
            caption.set_xalign(.5)
            widget.add(caption)
            widget.connect("clicked", self.clicked, target)
        else:
            widget = Gtk.Entry()
            widget.set_width_chars(4)
            widget.set_max_length(MAX_VALUE + 1)
            widget.connect("changed", self.changed, target)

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
        elif kind == "button":
            if old is None or old["label"] != node["label"]:
                widget.get_child().set_text(node["label"])
                widget.get_accessible().set_name(node["label"])
        elif kind == "input":
            if old is None or old["placeholder"] != node["placeholder"]:
                widget.set_placeholder_text(node["placeholder"])
                widget.get_accessible().set_name(node["placeholder"] or "Input")
            update_entry(widget, self.editor.displayed_value(node["target"]))

        if kind in ("button", "input"):
            if old is None or old["disabled"] != node["disabled"]:
                widget.set_sensitive(not node["disabled"])

    def reconcile(self, scene):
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
                previous_focus.grab_focus()
        elif not self.window.get_focus() or not self.window.get_focus().get_sensitive():
            self.initial_focus()

    def initial_focus(self):
        target = self.editor.scene.initial_focus()
        if target is not None:
            self.controls[target].grab_focus()

    def check_ready(self, *_):
        if self.closed or self.applying or not self.editor.scene:
            return
        target = self.editor.scene.initial_focus()
        focused = (
            self.controls[target].has_focus()
            if target is not None else self.window.is_active()
        )
        if self.editor.focus(
            self.window.get_mapped(), self.window.is_active(), focused,
        ):
            self.send(READY)

    def status(self, message):
        self.error.set_text(message)
        self.error.set_tooltip_text(message or None)
        self.error.set_visible(bool(message))

    def send(self, packet):
        if self.closed:
            return
        try:
            if self.channel.send(packet) == len(packet):
                return
        except OSError:
            pass
        self.disconnect()

    def flush(self):
        if self.closed:
            return
        packet = self.editor.next_packet()
        if packet is not None:
            self.send(packet)

    def changed(self, widget, target):
        if self.applying or self.closed or self.controls.get(target) != widget:
            return
        if not self.editor.change(target, widget.get_text()):
            if target in self.editor.drafts:
                self.status("Use one line of up to 256 UTF-8 bytes.")
            return
        if not self.editor.drafts:
            self.status("")
        self.flush()

    def clicked(self, widget, target):
        if self.applying or self.closed or self.controls.get(target) != widget:
            return
        if self.editor.click(target):
            self.flush()

    def receive(self, scene):
        if self.closed:
            return False
        if scene is None:
            self.disconnect()
            return False

        first = self.editor.scene is None
        self.applying = True
        try:
            updated = self.editor.accept(scene)
            self.window.set_title(scene.title)
            self.title.set_text(scene.title)
            self.reconcile(scene)
            if first:
                self.window.show_all()
                self.initial_focus()
            if scene.error:
                self.status(scene.error)
            elif self.editor.drafts:
                self.status("Check the highlighted input before continuing.")
            else:
                self.status("")
        finally:
            self.applying = False

        self.check_ready()
        if updated:
            self.send(UPDATED)
        self.flush()
        return False

    def key(self, _, event):
        if event.keyval == Gdk.KEY_Escape:
            self.window.destroy()
            return True
        # GTK handles Space, Tab, editing, selection and pointer activation.
        return False

    def disconnect(self):
        if not self.closed:
            self.failed = True
            self.window.destroy()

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
