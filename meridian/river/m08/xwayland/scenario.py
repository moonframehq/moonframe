"""Guest-only River integration test. Run via run.sh, never on a login display."""
import os
import re
import secrets
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image
from smoke import cleanup, require, wait_for

BLUE = (32, 64, 128)
GREEN = (32, 112, 80)
MENU = (255, 223, 153)
APPROACH = (909, 344)
TARGET_POINT = (910, 345)
X_SOCKET = Path("/tmp/.X11-unix/X0")
TARGET = Path("/lab/target")
LOGS = Path("/lab/evidence")


def authority(host, cookie):
    # Xauthority FamilyLocal record, network-order length-prefixed byte strings.
    fields = (host, b"0", b"MIT-MAGIC-COOKIE-1", cookie)
    return struct.pack(">H", 256) + b"".join(
        struct.pack(">H", len(field)) + field for field in fields)


def check_denied():
    # The authorized GTK window is already mapped. Demand an explicit X11
    # SetupFailed response to a second local connection with no cookie.
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(3)
        client.connect(str(X_SOCKET))
        client.sendall(struct.pack("<BBHHHHH", ord("l"), 0, 11, 0, 0, 0, 0))
        require(client.recv(1) == b"\0", "X server did not reject unauthenticated setup")
    print("X11 setup without cookie denied")


def focused(trace, target):
    # Only inspect the part appended since this click, never initial map focus.
    return re.search(rf"\.window_interaction,.*?\nfocus id={target}\n.*?render_finish windows=2",
                     trace, re.DOTALL)


def check_keys(trace):
    keys = re.findall(r"^key (\d+) (\S+)$", trace, re.MULTILINE)
    # US evdev D, E, M, O, Enter plus XKB's offset of eight.
    expected = [(str(code + 8), name) for code, name in
                zip((32, 18, 50, 24, 28), (*"demo", "Return"), strict=True)]
    require(keys == expected, f"unexpected X11 keys {keys}")


def keep_target(image):
    # Measure the two equal-height rows along the text-free left gutter.
    x, y = 875, 340
    require(image.getpixel((x, y)) == MENU, "missing menu gutter")
    top, bottom = y, y + 1
    while top and image.getpixel((x, top - 1)) == MENU:
        top -= 1
    while bottom < image.height and image.getpixel((x, bottom)) == MENU:
        bottom += 1
    require(72 <= bottom - top <= 160, f"unexpected popup bounds {top}..{bottom}")
    quarter = (bottom - top) // 4
    return (x, top + quarter), (x, bottom - quarter)


def check_menu_click(trace):
    events = [(action, (float(x), float(y))) for action, x, y in re.findall(
        r"^menu (motion|press|release) (\S+) (\S+) local ", trace, re.MULTILINE)]
    expected = [("motion", APPROACH), ("motion", TARGET_POINT),
                ("press", TARGET_POINT), ("release", TARGET_POINT)]
    print(f"menu expected={expected} GTK events={events}")
    require(events == expected, f"unexpected GTK popup coordinates {events}")
    require(re.findall(r"^hover (.*)$", trace, re.MULTILINE) == ["Keep take"],
            "expected GTK hover on Keep take only")


def split(trace):
    return all(re.search(pattern, trace, re.MULTILINE) for pattern in (
        r"^propose id=1 size=640x720$",
        r"^propose id=2 size=640x720$",
        r"^update id=1 at=0,0 actual=\d+x\d+ clip=640x720$",
        r"^(map|update) id=2 at=640,0 actual=640x720 clip=640x720$",
    ))


def session(root, children):
    base = dict(PATH="/usr/local/bin:/usr/bin:/bin", HOME=str(root),
                XDG_RUNTIME_DIR=str(root), XDG_CONFIG_HOME=str(root), LANG="C.UTF-8")

    def start(name, args, env, stdin=subprocess.DEVNULL):
        with (LOGS / f"{name}.log").open("wb") as log:
            children[name] = subprocess.Popen(args, env=env, cwd=root, stdin=stdin,
                                               stdout=log, stderr=subprocess.STDOUT,
                                               start_new_session=True)

    def read(name):
        return (LOGS / f"{name}.log").read_text(errors="replace")

    def wait(label, predicate):
        result = wait_for(label, predicate, children)
        print(label)
        return result

    def finish(name, expected=0):
        status = children[name].wait(timeout=8)
        require(status == expected, f"{name} exited {status}")
        del children[name]

    require(not any(X_SOCKET.parent.iterdir()), "expected an empty private X socket directory")
    auth = root / "authority"
    with auth.open("xb") as stream:
        stream.write(authority(socket.gethostname().encode(), secrets.token_bytes(16)))
    start("weston", ["weston", "--no-config", "--backend=headless", "--renderer=pixman",
                     "--shell=kiosk-shell.so", "--width=1280", "--height=720",
                     "--idle-time=0", "--socket=parent"], base)
    wait("Weston socket", (root / "parent").is_socket)
    start("river", ["river", "-log-level", "info"],
          dict(base, PATH="/lab/bin:" + base["PATH"], WLR_XWAYLAND="/lab/bin/Xwayland",
               XAUTHORITY=str(auth), WAYLAND_DISPLAY="parent",
               WLR_BACKENDS="wayland", WLR_RENDERER="pixman"))
    display, = wait("River socket", lambda: [p for p in root.glob("wayland-*") if p.is_socket()])
    require(re.fullmatch(r"wayland-[0-9]+", display.name), "unexpected nested socket")
    nested = dict(base, WAYLAND_DISPLAY=display.name)
    with socket.socket(socket.AF_UNIX) as wm:
        wm.connect(str(display))
        start("wm", [TARGET / "debug/meridian-river"], dict(base, WAYLAND_DEBUG="client"), wm)
    wait("Meridian ready", lambda: "render_finish windows=0" in read("wm")
         and "output size=1280x720" in read("wm"))
    require("bound river_window_manager_v1 version=6" in read("wm"), "expected WM protocol v6")
    require("initializing river version 0.5.2" in read("river")
            and "Creating wayland backend" in read("river"), "unexpected River version or backend")
    wait("private Xwayland listener :0", X_SOCKET.is_socket)

    def capture(name, samples):
        path = LOGS / f"{name}.png"

        def matches():
            subprocess.run(["grim", str(path)], env=nested, check=True, timeout=3)
            with Image.open(path) as image:
                require(image.size == (1280, 720), "unexpected output size")
                rgb = image.convert("RGB")
                return all(rgb.getpixel(point) == color for point, color in samples.items())

        wait(f"{name} pixels {samples}", matches)

    start("pointer", [TARGET / "pointer"], nested, subprocess.PIPE)
    start("keyboard", [TARGET / "keyboard"], nested, subprocess.PIPE)
    wait("persistent US keyboard ready", lambda: "ready us" in read("keyboard"))

    def pointer(x=0, y=0, button=0, down=0):
        pipe = children["pointer"].stdin
        pipe.write(f"{x} {y} {button} {down}\n".encode())
        pipe.flush()
        time.sleep(0.06)

    def press_release(button):
        pointer(button=button, down=1)
        pointer(button=button)

    def click(x, y, button=272):
        pointer(x, y)
        press_release(button)

    def focus(x, target):
        offset = len(read("wm"))
        click(x, 420)
        wait(f"pointer focus {target}", lambda: focused(read("wm")[offset:], target))

    def type_line(line):
        pipe = children["keyboard"].stdin
        pipe.write((line + "\n").encode("ascii"))
        pipe.flush()

    expected = []
    received = root / "foot.input"

    def terminal(line):
        type_line(line)
        expected.append(line)
        wait(f"foot received {line}", lambda: received.exists()
             and received.read_text().splitlines() == expected)

    start("foot", ["foot", "-S", "-a", "Console", "-f", "monospace:size=18",
                   "-o", "pad=16x16", "-o", "colors-dark.background=204080",
                   "sh", "-c", 'echo "Meridian   /   Wayland console"; while read -r line; do '
                   'echo "$line" >> foot.input; test "$line" = quit && break; done'],
          dict(nested, WAYLAND_DEBUG="client"))
    full = {(300, 400): BLUE, (980, 400): BLUE}
    capture("native", full)
    terminal("before")
    start("notes", [sys.executable, "-I", "-u", Path(__file__).with_name("notes.py").resolve()],
          dict(base, DISPLAY=":0", XAUTHORITY=str(auth), GDK_BACKEND="x11"))
    wait("GTK X11 window", lambda: "X11 xid " in read("notes"))
    wait("split geometry", lambda: split(read("wm")))
    check_denied()
    pair = {(300, 400): BLUE, (620, 400): BLUE, (641, 400): GREEN, (1260, 400): GREEN}
    capture("mapped", pair)
    focus(300, 1)
    terminal("together")
    offset = len(read("notes"))
    focus(900, 2)
    wait("X11 button", lambda: "press 1" in read("notes")[offset:].splitlines())
    wait("GTK entry focused", lambda: "focus True" in read("notes")[offset:].splitlines())
    type_line("demo")
    wait("X11 received demo", lambda: "input demo" in read("notes").splitlines())
    check_keys(read("notes"))
    capture("split", pair)

    click(860, 320, 273)
    wait("context click", lambda: "press 3" in read("notes").splitlines())
    capture("popup", {**pair, (875, 340): MENU})
    with Image.open(LOGS / "popup.png") as image:
        keep, discard = keep_target(image.convert("RGB"))
    # Enter the new override-redirect surface before moving within it. A direct
    # jump to (910, 345) triggered Discard on River 0.5.2 despite the WM trace.
    require(keep[1] == TARGET_POINT[1], f"unexpected Keep row center {keep}")
    offset = len(read("notes"))
    # Preserve the 60 ms cadence between both moves, press and release.
    pointer(*APPROACH)
    click(*TARGET_POINT)
    wait("GTK menu button release", lambda: "menu release " in read("notes")[offset:])
    check_menu_click(read("notes")[offset:])
    selected = wait("X11 popup activated", lambda: re.findall(
        r"^selected (.*)$", read("notes"), re.MULTILINE))
    require(selected == ["Keep take"], f"wrong popup action {selected}")
    capture("selected", {**pair, (875, 340): GREEN, keep: GREEN, discard: GREEN})
    require([s for s in read("notes").splitlines() if s.startswith("input ")] == ["input demo"],
            "unexpected X11 input")
    require("new id=3" not in read("wm"), "popup became a third managed tile")

    # Crash the exact child we spawned. No XID, WM-supplied PID or name lookup.
    offset = len(read("wm"))
    children["notes"].kill()
    finish("notes", -signal.SIGKILL)
    wait("native focus restored", lambda: re.search(
        r"closed id=2 mapped=true.*propose id=1 size=1280x720.*focus id=1.*render_finish windows=1",
        read("wm")[offset:], re.DOTALL))
    terminal("survived")
    capture("restored", full)
    require(re.search(r"wl_pointer[#@]\d+\.button", read("foot")), "missing native pointer event")
    require(re.search(r"wl_keyboard[#@]\d+\.enter", read("foot")), "missing native keyboard entry")
    type_line("quit")
    finish("foot")
    finish("wm")
    require("finished" in read("wm").splitlines(), "missing WM shutdown handshake")
    require(received.read_text().splitlines() == expected + ["quit"], "unexpected foot input")
    (LOGS / "foot.input").write_bytes(received.read_bytes())


def main():
    require(Path("/.dockerenv").exists() and os.getuid() != 0 and Path("/lab/bin/Xwayland").is_file(),
            "use the disposable Docker runner")
    os.umask(0o077)
    children = {}
    with tempfile.TemporaryDirectory(prefix="meridian-x11-", dir="/tmp") as directory:
        try:
            session(Path(directory), children)
        finally:
            cleanup(children)
    print("PASS mixed X11 and Wayland session")


if __name__ == "__main__":
    main()
