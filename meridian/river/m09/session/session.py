#!/usr/bin/python3
"""M09 guest supervisor and the fixed foreground program for both foot PTYs."""

import os
from pathlib import Path
import re
import selectors
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time


PANES = {"Workspace": "204080", "Console": "207050"}
SCRIPT = "/opt/meridian/session.py"


def guest_mode(cmdline, uid, euid):
    flags = cmdline.split()
    if uid != 1000 or euid != 1000 or "meridian.lab=1" not in flags:
        raise RuntimeError("requires meridian.lab=1 and uid 1000")
    return "meridian.interactive=1" in flags


def environment(source, root):
    if source["XDG_RUNTIME_DIR"] != "/run/user/1000" or source["LIBSEAT_BACKEND"] != "seatd":
        raise RuntimeError("expected the M09 runtime and seatd")
    return dict(PATH=source["PATH"], HOME=source["HOME"], LANG="C.UTF-8",
                XDG_RUNTIME_DIR=str(root), XDG_CONFIG_HOME=str(root))


def foot_command(name):
    return [
        "foot", "-S", "-a", f"meridian.{name.lower()}", "-T", f"Meridian | {name}",
        "-f", "DejaVu Sans Mono:size=16", "-o", "pad=24x24", "-o", "resize-by-cells=no",
        "-o", f"colors-dark.background={PANES[name]}", "-o", "colors-dark.foreground=f5f9ff",
        "/usr/bin/python3", "-I", "-B", SCRIPT, name,
    ]


def banner(name):
    if name == "Workspace":
        accent = "136;212;255"
        title = "01   Workspace"
        detail = "Alpine Linux   /   arm64\nRiver 0.5.2    /   DRM"
    else:
        accent = "158;255;203"
        title = "02   Console"
        detail = "Type \033[1mmeridian\033[0m and press Enter.\nType quit to end the session."
    color = f"\033[38;2;{accent}m"
    return (f"\n{color}\033[1mM E R I D I A N\n{'━' * 14}\033[0m\n\n"
            f"\033[1m{title}\033[0m\n\n{detail}\n")


def reply(line):
    if line == b"meridian\n":
        return b"input", "\033[1m✓  Meridian received\033[0m"
    if line == b"quit\n":
        return b"quit", "Closing Meridian…"
    return None, "Enter meridian or quit."


def terminal(name):
    # Only fixed events cross the control socket. No shell or typed arguments.
    root = Path(os.environ["XDG_RUNTIME_DIR"])
    with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as channel, \
            selectors.DefaultSelector() as events:
        channel.bind(str(root / name))
        channel.connect(str(root / "control"))
        events.register(channel, selectors.EVENT_READ)
        events.register(sys.stdin, selectors.EVENT_READ)
        print(banner(name))
        prompt = "\n\033[1m›\033[0m "
        print(prompt, end="", flush=True)
        channel.send(b"prompt")
        while True:
            for key, _ in events.select():
                if key.fileobj is channel:
                    if channel.recv(16) == b"stop":
                        return
                    continue
                # The PTY is canonical. Read one line without buffering the next.
                line = os.read(sys.stdin.fileno(), 4096)
                if not line:
                    raise RuntimeError("terminal input closed")
                event, message = reply(line)
                print(message, end="" if event == b"quit" else prompt, flush=True)
                if event:
                    channel.send(event)
                if event == b"quit":
                    events.unregister(sys.stdin)


def authenticate(sock, pid):
    peer = sock.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i"))
    if struct.unpack("3i", peer)[:2] != (pid, 1000):
        raise RuntimeError("Wayland peer is not our River process")


def connect_river(root, river, deadline):
    # River creates its listener asynchronously. Retry only during startup.
    while time.monotonic() < deadline:
        if river.poll() is not None:
            raise RuntimeError(f"River exited {river.returncode} before listen")
        for path in root.glob("wayland-*"):
            if re.fullmatch(r"wayland-[0-9]+", path.name) and path.is_socket():
                sock = socket.socket(socket.AF_UNIX)
                try:
                    sock.settimeout(1)
                    sock.connect(str(path))
                    sock.setblocking(True)
                    authenticate(sock, river.pid)
                    return path.name, sock
                except (FileNotFoundError, ConnectionRefusedError):
                    sock.close()
                except BaseException:
                    sock.close()
                    raise
        time.sleep(0.04)
    raise TimeoutError("waiting for River listener")


class Startup:
    """Consume plain-mode WM traces in order, allowing repeated transactions."""

    def __init__(self):
        self.expected = iter((
            ("bound river_window_manager_v1 version=6", None),
            ("output size=", None),
            ("render_finish windows=0", "Workspace"),
            ("map id=1 ", None),
            ("render_finish windows=1", "Console"),
            ("focus id=2", None),
            ("manage_finish windows=2", None),
            ("map id=2 ", None),
            ("render_finish windows=2", "tiled"),
        ))
        self.step = next(self.expected)
        self.prompts = set()

    def trace(self, line):
        if self.step:
            pattern, action = self.step
            if line == pattern or (pattern.endswith((" ", "=")) and line.startswith(pattern)):
                self.step = next(self.expected, None)
                return action
        return None

    def ready(self):
        return self.step is None and self.prompts == PANES.keys()


def log(message):
    print(f"session: {message}", file=sys.stderr, flush=True)


def supervise(root, interactive, children):
    base = environment(os.environ, root)
    deadline = time.monotonic() + 60
    startup = Startup()
    buffers = {}
    ready = received = closing = finished = False
    with selectors.DefaultSelector() as events, socket.socket(
            socket.AF_UNIX, socket.SOCK_DGRAM) as control:
        control.bind(str(root / "control"))
        events.register(control, selectors.EVENT_READ)

        def start(name, argv, env, stdin=subprocess.DEVNULL):
            log(f"starting {name}")
            child = subprocess.Popen(argv, env=env, cwd=root, stdin=stdin,
                                     stdout=subprocess.PIPE, start_new_session=True)
            children[name] = child
            events.register(child.stdout, selectors.EVENT_READ, name)
            buffers[name] = b""
            return child

        river = start("river", ["river", "-no-xwayland", "-log-level", "info"],
                      dict(base, LIBSEAT_BACKEND="seatd", WLR_BACKENDS="drm,libinput",
                           WLR_RENDERER="pixman"))
        display, stream = connect_river(root, river, deadline)
        with stream:
            start("wm", ["/usr/bin/meridian-river"], base, stream)

        while True:
            remaining = None if deadline is None else deadline - time.monotonic()
            if remaining is not None and remaining <= 0:
                phase = "shutdown" if closing else "keyboard input" if ready else startup.step
                raise TimeoutError(f"waiting for {phase}, prompts={startup.prompts}")
            for key, _ in events.select(remaining):
                if key.fileobj is control:
                    event, address = control.recvfrom(32)
                    name = Path(address).name
                    if name not in PANES or address != str(root / name) or closing:
                        continue
                    if event == b"prompt":
                        startup.prompts.add(name)
                    elif event == b"input" and ready and not received:
                        received = True
                        log(f"{name} confirmed keyboard input")
                        print("M09 INPUT", flush=True)
                        if not interactive:
                            deadline = time.monotonic() + 120
                    elif event == b"quit":
                        if not interactive and not received:
                            raise RuntimeError("quit before keyboard confirmation")
                        closing = True
                        deadline = time.monotonic() + 10
                        for pane in PANES:
                            control.sendto(b"stop", str(root / pane))
                    continue

                name = key.data
                data = os.read(key.fd, 8192)
                if not data:
                    events.unregister(key.fileobj)
                    status = children[name].wait(timeout=2)
                    if not closing or status or name == "river":
                        raise RuntimeError(f"{name} exited {status}")
                    del children[name]
                    if set(children) == {"river"}:
                        if not finished:
                            raise RuntimeError("missing WM finished handshake")
                        return
                    continue
                lines = (buffers[name] + data).split(b"\n")
                buffers[name] = lines.pop()
                for raw in lines:
                    line = raw.decode(errors="replace")
                    if name != "wm" or not ready or closing:
                        log(f"{name} {line}")
                    if name == "wm":
                        finished |= line == "finished"
                        action = startup.trace(line)
                        if action in PANES:
                            start(action, foot_command(action), dict(base, WAYLAND_DISPLAY=display))
            if not ready and startup.ready():
                ready = True
                deadline = None if interactive else time.monotonic() + 120
                print("M09 READY", flush=True)


def cleanup(children):
    for name, child in reversed(list(children.items())):
        try:
            os.killpg(child.pid, signal.SIGTERM)
            child.wait(timeout=3)
        except ProcessLookupError:
            child.wait(timeout=1)
        except subprocess.TimeoutExpired:
            log(f"forcing {name} to exit")
            os.killpg(child.pid, signal.SIGKILL)
            child.wait(timeout=2)


def main():
    interactive = guest_mode(Path("/proc/cmdline").read_text(), os.getuid(), os.geteuid())
    if len(sys.argv) == 2 and sys.argv[1] in PANES:
        terminal(sys.argv[1])
        return
    if len(sys.argv) != 1:
        raise RuntimeError("unexpected session arguments")

    def terminate(*_):
        raise SystemExit(128 + signal.SIGTERM)

    signal.signal(signal.SIGTERM, terminate)
    children = {}
    with tempfile.TemporaryDirectory(dir="/run/user/1000", prefix="m09-") as directory:
        try:
            supervise(Path(directory), interactive, children)
        finally:
            cleanup(children)


if __name__ == "__main__":
    main()
