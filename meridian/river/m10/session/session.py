#!/usr/bin/python3
"""M10 guest supervisor. Only this process writes to the serial console."""

from __future__ import annotations

from contextlib import contextmanager
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import selectors
import signal
import socket
import subprocess
import sys
import tempfile
import time

from base_session import connect_river, environment, guest_mode, log
from registry import APPS as CATALOG


@dataclass(frozen=True)
class App:
    title: str
    argv: list[str]
    markers: tuple[bytes, ...]


PYTHON = ("/usr/bin/python3", "-Bu")
MAX_APPS = 3
HOTKEYS = {
    b"DESK 1": ("desk", 1),
    b"DESK 2": ("desk", 2),
    b"NEXT": ("cycle", 1),
    b"PREV": ("cycle", -1),
    b"HOME": ("home", None),
}


def launch_spec(entry):
    # The registry pins native and saved kinds to specific IDs. Only the
    # validated ID is passed as data to one of two fixed entry points.
    name = entry["id"]
    native = entry["kind"] == "native"
    script = "/opt/meridian/apps.py" if native else "/opt/meridian/render.py"
    if entry["kind"] == "panel":
        markers = (b"UPDATED",)
    elif name == "files":
        markers = (b"RESTORED",)
    else:
        markers = (b"RESTORED", b"SAVED")
    return App(entry["title"], [*PYTHON, script, name], markers)


# Insertion order keeps snapshots in launcher order, independent of launch order.
APPS = {entry["id"]: launch_spec(entry) for entry in CATALOG}
READ = selectors.EVENT_READ
WRITE = selectors.EVENT_WRITE


def require_guest(cmdline, uid, euid):
    guest_mode(cmdline, uid, euid)
    if "meridian.m10=1" not in cmdline.split():
        raise RuntimeError("requires meridian.m10=1")


def unique_keys(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate key")
    return result


def request(packet):
    # recv(1024) also rejects an oversized packet truncated to exactly 1024.
    if len(packet) >= 1024:
        return None
    try:
        value = json.loads(packet.decode("utf-8"), object_pairs_hook=unique_keys)
    except (ValueError, RecursionError):
        return None
    if value == {"action": "shutdown"}:
        return "shutdown"
    if value == {"action": "home"}:
        return ("home", None)
    if not isinstance(value, dict):
        return None
    for action, field, allowed in (("desk", "desk", (1, 2)), ("cycle", "direction", (-1, 1))):
        arg = value.get(field)
        # JSON true and 1.0 compare equal to 1 in Python.
        if type(arg) is int and arg in allowed and value == {"action": action, field: arg}:
            return (action, arg)
    for app in APPS:
        if value == {"action": "launch", "app": app}:
            return app
        if value == {"action": "focus", "app": app}:
            return ("focus", app)
    return None


@contextmanager
def wakeups(events):
    # Signals must not raise between fork and registration of a child. Wake
    # select even if a descendant is keeping a dead child's stdout open.
    reader, writer = socket.socketpair()
    with reader, writer:
        reader.setblocking(False)
        writer.setblocking(False)
        events.register(reader, READ, "signals")
        old_fd = signal.set_wakeup_fd(writer.fileno(), warn_on_full_buffer=False)
        old = {}
        interrupted = []

        def handle(signum, frame):
            if signum != signal.SIGCHLD:
                interrupted[:] = [signum]

        try:
            for sig in (signal.SIGCHLD, signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
                old[sig] = signal.signal(sig, handle)
            yield interrupted
        finally:
            for sig, handler in old.items():
                signal.signal(sig, handler)
            signal.set_wakeup_fd(old_fd)
            events.unregister(reader)


def send_signal(process, sig):
    # No other waiter. An unreaped leader reserves its PID even across the
    # poll/killpg race. In particular, connect_river may already have reaped it.
    if process.poll() is None:
        try:
            os.killpg(process.pid, sig)
        except ProcessLookupError:
            pass


def cleanup(children):
    remaining = [child.process for child in reversed(list(children.values()))]
    for sig, seconds in ((signal.SIGTERM, 3), (signal.SIGKILL, 2)):
        for process in remaining:
            send_signal(process, sig)
        end = time.monotonic() + seconds
        for process in remaining:
            try:
                process.wait(timeout=max(0, end - time.monotonic()))
            except subprocess.TimeoutExpired:
                pass
        remaining = [p for p in remaining if p.returncode is None]
        if not remaining:
            break
    for child in children.values():
        if child.process.stdout:
            child.process.stdout.close()
    if remaining:
        raise TimeoutError("could not reap guest processes")


@dataclass
class Child:
    process: subprocess.Popen
    partial: bytes | None = b""
    window: int | None = None
    drawn: bool = False
    ready: bool = False
    pending_updates: int = 0
    deadline: float | None = None
    timed_out: bool = False

    def lines(self, data):
        # None discards the rest of an oversized line, including any suffix
        # that would otherwise look like a legitimate marker.
        chunks = data.split(b"\n")
        for chunk in chunks[:-1]:
            if self.partial is not None and len(self.partial) + len(chunk) <= 256:
                yield self.partial + chunk
            self.partial = b""
        if self.partial is not None:
            self.partial += chunks[-1]
            if len(self.partial) > 256:
                self.partial = None


class Windows:
    """Desktop traces count all toplevels, including hidden ones."""

    def __init__(self):
        self.bound = self.output = self.stable = False
        self.live = set()
        self.mapped = set()
        self.focus = None
        self.managed = False
        self.applied_views = 0
        self.finished = False

    def trace(self, line):
        if line == b"bound river_window_manager_v1 version=6":
            self.bound = True
        elif self.bound and re.fullmatch(rb"output size=[1-9]\d*x[1-9]\d*", line):
            self.output = True
        elif match := re.fullmatch(rb"new id=(\d+)", line):
            window = int(match[1])
            self.live.add(window)
            self.focus = None
            self.stable = self.managed = False
            return window
        elif match := re.fullmatch(rb"closed id=(\d+) mapped=(?:true|false)", line):
            window = int(match[1])
            self.live.discard(window)
            self.mapped.discard(window)
            self.focus = None
            self.stable = self.managed = False
        elif match := re.fullmatch(rb"view_applied count=(\d+)", line):
            self.applied_views = int(match[1])
            self.stable = self.managed = False
        elif match := re.fullmatch(rb"focus id=(\d+)", line):
            self.focus = int(match[1])
            self.stable = self.managed = False
        elif line == b"focus cleared":
            self.focus = None
            self.stable = self.managed = False
        elif line == b"manage_finish windows=%d" % len(self.live):
            self.managed = True
        elif match := re.match(rb"map id=(\d+) ", line):
            self.mapped.add(int(match[1]))
        elif line == b"render_finish windows=%d" % len(self.live):
            self.stable = (self.output and self.managed and self.live == self.mapped
                           and (not self.live or self.focus in self.live))
        elif line == b"finished":
            self.finished = True


class Session:
    def __init__(self, root, events):
        self.root = root
        self.events = events
        self.children = {}
        self.windows = Windows()
        self.control = None
        self.outgoing = None
        self.sent_views = 0
        self.desktop = None
        self.pending_view = None
        self.desk = 1
        self.members = {}
        self.last = {1: None, 2: None}
        self.focused = None
        self.requested = None
        self.queued = []
        self.closing = False
        self.deadline = time.monotonic() + 60

    def start(self, name, argv, env, stdin=subprocess.DEVNULL, pass_fds=(),
              stderr=subprocess.DEVNULL):
        log(f"starting {name}")
        process = subprocess.Popen(
            argv, env=env, cwd=self.root, stdin=stdin, pass_fds=pass_fds,
            stdout=subprocess.DEVNULL if name == "river" else subprocess.PIPE,
            stderr=stderr, start_new_session=True,
        )
        self.children[name] = child = Child(process)
        if process.stdout:
            self.events.register(process.stdout, READ, name)
        return child

    def boot(self):
        base = environment(os.environ, self.root)
        river = self.start("river", ["river", "-no-xwayland", "-log-level", "info"],
                           dict(base, LIBSEAT_BACKEND="seatd", WLR_BACKENDS="drm,libinput",
                                WLR_RENDERER="pixman"))
        display, stream = connect_river(self.root, river.process, self.deadline)
        with stream:
            self.desktop, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM)
            with peer:
                self.desktop.setblocking(False)
                self.start("wm", ["/usr/bin/meridian-river", "--desktop"], base,
                           stdin=stream, stderr=peer)
        self.gtk = dict(base, WAYLAND_DISPLAY=display, GDK_BACKEND="wayland",
                        NO_AT_BRIDGE="1", GSETTINGS_BACKEND="memory", PYTHONNOUSERSITE="1")

    def shell(self):
        self.control, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        with peer:
            self.control.setblocking(False)
            self.events.register(self.control, READ, "control")
            fd = peer.fileno()
            self.start("shell", [*PYTHON, "/opt/meridian/shell.py"],
                       dict(self.gtk, MERIDIAN_FD=str(fd)), pass_fds=(fd,))
        self.publish()

    def occupied(self, desk):
        # Reserve a tile from admission through reap and WM cleanup.
        return [name for name in APPS if self.members.get(name) == desk]

    def available(self, name):
        child = self.children.get(name)
        return (child is not None and child.ready and not child.timed_out
                and child.process.returncode is None and not child.process.stdout.closed
                and child.window in self.windows.live and child.window in self.windows.mapped)

    def starting(self):
        return bool(self.queued) or any(
            name in APPS and not child.ready for name, child in self.children.items())

    def remember_focus(self):
        # Only a completed manage/render establishes keyboard focus. Pointer
        # focus and the WM's fallback after a close use the same trace.
        # An older render can complete after a newer command was sent.
        # Keep its destination for rapid cycles until River catches up.
        if self.windows.applied_views != self.sent_views:
            return
        self.requested = None
        focused = next((name for name in self.occupied(self.desk)
                        if self.available(name)
                        and self.children[name].window == self.windows.focus), None)
        if focused is not None:
            self.last[self.desk] = focused
        if focused != self.focused:
            self.focused = focused
            self.publish()

    def cancel_view(self):
        if self.pending_view is not None:
            self.events.unregister(self.desktop)
            self.pending_view = None

    def send_view(self, desk, target):
        # Rebuild from live IDs on every retry. A blocked datagram may outlive
        # a window, and a relaunched app gets a different creation ID.
        if target is not None and (
                self.members.get(target) != desk or not self.available(target)):
            target = None
        focus = self.children[target].window if target is not None else 1
        hidden = []
        for name in self.occupied(3 - desk):
            child = self.children.get(name)
            if child and child.window in self.windows.live and child.window != 1:
                hidden.append(child.window)
        packet = " ".join(map(str, ("view", focus, *hidden))).encode("ascii")
        try:
            if self.desktop.send(packet) != len(packet):
                raise OSError("short desktop datagram")
        except BlockingIOError:
            if self.pending_view is None:
                self.events.register(self.desktop, WRITE, "desktop")
            self.pending_view = (desk, target)
            return ""
        except OSError:
            self.cancel_view()
            return "Could not switch windows"

        self.cancel_view()
        # A successful datagram commits membership visibility. Never claim a
        # requested app actually has focus until the WM confirms the render.
        if desk != self.desk or target != self.focused:
            self.focused = None
        self.desk = desk
        self.sent_views += 1
        self.requested = (desk, target)
        return ""

    def retry_view(self):
        if self.pending_view is None or self.closing:
            return
        notice = self.send_view(*self.pending_view)
        if self.pending_view is None:
            self.publish(notice)

    def navigate(self, action, arg):
        if self.starting():
            self.publish("Wait for apps to finish opening")
            return
        # Compose rapid cycles against the last requested destination while
        # retaining the last confirmed focus for authorizing child shortcuts.
        intent = self.pending_view or self.requested
        desk, target = intent if intent is not None else (self.desk, self.focused)
        if action == "focus":
            if arg not in self.members or not self.available(arg):
                self.publish("App is not available")
                return
            desk, target = self.members[arg], arg
        elif action == "desk":
            desk = arg
            apps = [name for name in self.occupied(desk) if self.available(name)]
            target = self.last[desk]
            if target not in apps:
                target = apps[0] if apps else None
        elif action == "cycle":
            apps = [name for name in self.occupied(desk) if self.available(name)]
            if not apps:
                target = None
            elif target in apps:
                target = apps[(apps.index(target) + arg) % len(apps)]
            else:
                target = apps[0] if arg == 1 else apps[-1]
        else:
            target = None
        self.publish(self.send_view(desk, target))

    def shortcut(self, name, child, line):
        if (self.closing or not self.windows.stable or self.focused != name
                or self.members.get(name) != self.desk or not self.available(name)
                or self.windows.focus != child.window or child.process.poll() is not None):
            return
        self.navigate(*HOTKEYS[line])

    def publish(self, notice=""):
        if self.closing:
            return
        state = dict(running=self.occupied(self.desk), other=self.occupied(3 - self.desk),
                     desk=self.desk, focused=self.focused, notice=notice)
        self.outgoing = json.dumps(state, separators=(",", ":")).encode()
        self.flush()

    def flush(self):
        # Keep one current snapshot. Backpressure incoming requests until
        # the shell has room for the response, while WM and app reads continue.
        if self.outgoing is None:
            return
        try:
            if self.control.send(self.outgoing) != len(self.outgoing):
                raise RuntimeError("short shell packet")
        except BlockingIOError:
            self.events.modify(self.control, WRITE, "control")
        else:
            self.outgoing = None
            self.events.modify(self.control, READ, "control")

    def receive(self):
        if self.closing or self.outgoing is not None:
            return
        packet = self.control.recv(1024)
        if not packet:
            raise RuntimeError("shell disconnected")
        action = request(packet)
        if not action or not self.children["shell"].ready:
            self.publish("Request rejected")
        elif isinstance(action, tuple):
            self.navigate(*action)
        elif action == "shutdown":
            if self.members:
                self.publish("Close open apps before shutting down")
                return
            self.cancel_view()
            self.publish()
            self.closing = True
            self.deadline = time.monotonic() + 10
            # The shell treats a hangup as a session failure. Keep its peer
            # open until shutdown completes, without accepting more requests.
            self.events.unregister(self.control)
            send_signal(self.children["shell"].process, signal.SIGTERM)
        elif action in self.members:
            self.publish("Already open")
        elif self.pending_view is not None:
            self.publish("Wait for the workspace switch")
        elif len(self.occupied(self.desk)) >= MAX_APPS:
            self.publish("Close an app to open another")
        else:
            self.members[action] = self.desk
            self.queued.append(action)
            if not self.launch():
                self.publish()

    def launch(self):
        """Return whether an attempted launch published a fresh snapshot."""
        # A view applied in the same manage sequence as a new window
        # would steal startup focus. Reserve the slot now but only spawn
        # after the latest view has completed its manage/render sequence.
        if self.sent_views != self.windows.applied_views or not self.windows.stable:
            return False
        # Serialize startup only. The WM trace has creation IDs but no app
        # names. Once mapped, all apps can run and close independently.
        if not self.queued or any(name in APPS and not child.ready
                                  for name, child in self.children.items()):
            return False
        while self.queued:
            name = self.queued.pop(0)
            try:
                child = self.start(name, APPS[name].argv, self.gtk)
            except OSError:
                if name in self.children:
                    raise
                del self.members[name]
                self.publish("Could not start " + APPS[name].title)
                continue
            child.deadline = time.monotonic() + 60
            self.publish()
            break
        return True

    def trace(self, line):
        was_stable = self.windows.stable
        window = self.windows.trace(line)
        if window is not None:
            for name, child in self.children.items():
                if name in ("shell", *APPS) and child.window is None:
                    child.window = window
                    break
        if self.windows.stable and not self.windows.live and "shell" not in self.children:
            if not self.closing:
                self.shell()
        elif (not was_stable and self.windows.stable and not self.closing
              and "shell" in self.children):
            self.remember_focus()

    def read(self, name, stream):
        child = self.children[name]
        data = os.read(stream.fileno(), 8192)
        if not data:
            self.events.unregister(stream)
            stream.close()
            return
        for line in child.lines(data):
            if name == "wm":
                self.trace(line)
            elif line == b"READY":
                child.drawn = True
            elif name in APPS and line in HOTKEYS:
                self.shortcut(name, child, line)
            elif name in APPS and line in APPS[name].markers:
                # The renderer and WM use independent pipes. An action can
                # follow READY in this read before we see the WM render.
                if line == b"UPDATED" and not child.ready:
                    if child.drawn:
                        child.pending_updates += 1
                else:
                    print("M10", name.upper(), line.decode("ascii"), flush=True)

    def progress(self):
        wm = self.windows
        for name, child in list(self.children.items()):
            status = child.process.returncode
            if name == "river":
                if status is not None:
                    raise RuntimeError(f"River exited {status}")
                continue
            eof = child.process.stdout.closed
            gone = child.window is not None and child.window not in wm.live
            if status is not None or eof or gone:
                if name in ("shell", "wm") and not self.closing:
                    raise RuntimeError(f"lost {name}")
                if name in APPS and self.focused == name:
                    self.focused = None
                    self.publish()
                if name in APPS and not child.timed_out:
                    child.deadline = min(child.deadline or float("inf"), time.monotonic() + 10)
                if status is None or not eof:
                    continue
                if name == "wm":
                    if status or not wm.finished:
                        raise RuntimeError("missing clean WM finished handshake")
                elif name == "shell":
                    if status not in (0, -signal.SIGTERM):
                        raise RuntimeError(f"shell exited {status}")
                else:
                    # A crash before creating a toplevel needs no WM close.
                    # Otherwise require that exact ID gone and a fresh focus,
                    # manage and render. With one window this must be shell.
                    if not wm.stable or ((child.drawn or child.window is not None) and not gone):
                        continue
                    del self.children[name]
                    desk = self.members.pop(name)
                    if self.last[desk] == name:
                        self.last[desk] = None
                    if self.requested is not None and self.requested[1] == name:
                        self.requested = None
                    if self.pending_view is not None and self.pending_view[1] == name:
                        self.pending_view = (self.pending_view[0], None)
                    notice = ""
                    if status or child.timed_out:
                        notice = APPS[name].title + " stopped unexpectedly"
                    self.publish(notice)
                    print("M10", name.upper(), "CLOSED", flush=True)
                    continue
                del self.children[name]
            elif not self.closing and child.drawn and not child.ready and wm.stable and (
                    child.window in wm.mapped):
                child.ready = True
                child.deadline = None
                if name == "shell":
                    self.deadline = None
                    print("M10 READY", flush=True)
                else:
                    print("M10", name.upper(), "READY", flush=True)
                    for _ in range(child.pending_updates):
                        print("M10", name.upper(), "UPDATED", flush=True)
                    child.pending_updates = 0
                    # READY and the WM render arrive on independent pipes.
                    if wm.focus == child.window and self.members[name] == self.desk:
                        self.remember_focus()
        self.launch()

    def timeout(self):
        now = time.monotonic()
        if self.deadline is not None and now >= self.deadline:
            raise TimeoutError("shutdown" if self.closing else "startup")
        deadlines = [self.deadline] if self.deadline is not None else []
        for name, child in self.children.items():
            if child.deadline is None:
                continue
            if now >= child.deadline:
                if child.timed_out:
                    raise TimeoutError(f"waiting for {name} cleanup")
                send_signal(child.process, signal.SIGKILL)
                child.timed_out = True
                child.deadline = now + 5
            deadlines.append(child.deadline)
        return min(deadlines) - now if deadlines else None

    def run(self, interrupted):
        try:
            self.boot()
            while not interrupted:
                ready = self.events.select(self.timeout())
                # Consume available WM focus/close traces before interpreting
                # a shortcut from another ready descriptor in the same batch.
                for key, mask in sorted(ready, key=lambda item: item[0].data != "wm"):
                    if key.data == "signals":
                        key.fileobj.recv(4096)
                        for child in self.children.values():
                            child.process.poll()
                    elif key.fileobj is self.desktop:
                        self.retry_view()
                    elif key.data == "control":
                        if mask & WRITE:
                            self.flush()
                        if mask & READ:
                            self.receive()
                    else:
                        self.read(key.data, key.fileobj)
                self.progress()
                if self.closing and self.children.keys() == {"river"}:
                    return
            raise InterruptedError("guest session interrupted")
        finally:
            if self.control is not None:
                self.control.close()
            if self.desktop is not None:
                self.desktop.close()
            cleanup(self.children)


def main():
    flags = Path("/proc/cmdline").read_text()
    require_guest(flags, os.getuid(), os.geteuid())
    if len(sys.argv) != 1:
        raise RuntimeError("unexpected session arguments")
    with tempfile.TemporaryDirectory(dir="/run/user/1000", prefix="m10-") as root:
        with selectors.DefaultSelector() as events, wakeups(events) as interrupted:
            Session(Path(root), events).run(interrupted)
    if "meridian.verify=1" in flags.split() and "meridian.interactive=1" not in flags.split():
        # Only the disposable two-boot proof uses a fixed note. Re-read the
        # bounded file as the desktop user once all writers have exited.
        from apps import NOTE, preview
        if preview(Path.home(), NOTE).text != "morning tide":
            raise RuntimeError("verification note mismatch")
        print("M10 VERIFIED", flush=True)


if __name__ == "__main__":
    main()
