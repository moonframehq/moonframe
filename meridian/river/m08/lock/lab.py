"""Private Linux integration cases. Invoke through run.sh only."""
import os
import re
import signal
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

from coordinator import Coordinator, LockFailure

RIVER = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(RIVER))
from smoke import cleanup, require, wait_for


def messages(trace, interface):
    # libwayland prints "object#3.event()", wayland-rs "object@3.event, ()".
    return re.findall(rf"\b{re.escape(interface)}[#@]\d+\.(\w+)(?:, )?\(", trace)


def session_events(wm):
    return [event for event in messages(wm, "river_window_manager_v1")
            if event.startswith("session_")]


def confirmed(locker, wm):
    # The fixture runs one foreground locker on a fresh compositor. Require
    # both sides to agree. Neither a painted frame nor readiness alone suffices.
    lock_events = messages(locker, "ext_session_lock_v1")
    return lock_events.count("locked") == 1 and not {
        "finished", "unlock_and_destroy", "destroy"
    }.intersection(lock_events) and session_events(wm) == ["session_locked"]


def keys(trace):
    return messages(trace, "wl_keyboard").count("key")


# Raw mode records even a single Escape without submitting a line to anything.
READER = """
import os, sys, tty
tty.setraw(0)
print("Meridian | Terminal input probe", flush=True)
with open(sys.argv[1], "xb", buffering=0) as sink:
    while data := os.read(0, 256):
        sink.write(data)
"""


def exercise(case, root, logs, children):
    bus = f"unix:path={root}/no-bus"
    base = dict(PATH="/usr/bin:/bin", LANG="C.UTF-8", HOME=str(root),
                XDG_CONFIG_HOME=str(root), XDG_RUNTIME_DIR=str(root),
                DBUS_SESSION_BUS_ADDRESS=bus, DBUS_SYSTEM_BUS_ADDRESS=bus)

    def start(name, args, env, stdin=subprocess.DEVNULL, pass_fds=()):
        with (logs / f"{name}.log").open("xb") as stream:
            child = subprocess.Popen(args, cwd=root, env=env, stdin=stdin, stdout=stream,
                                     stderr=subprocess.STDOUT, pass_fds=pass_fds,
                                     start_new_session=True)
        children[name] = child
        return child

    def read(name):
        return (logs / f"{name}.log").read_text(errors="replace")

    start("weston", ["weston", "--no-config", "--backend=headless", "--renderer=pixman",
                     "--shell=kiosk-shell.so", "--width=1280", "--height=720",
                     "--idle-time=0", "--socket=parent"], base)
    wait_for("Weston", (root / "parent").is_socket, children)
    river = start("river", ["river", "-no-xwayland", "-log-level", "info"],
                  dict(base, WAYLAND_DISPLAY="parent", WLR_BACKENDS="wayland",
                       WLR_RENDERER="pixman"))
    display, = wait_for("nested socket", lambda: [
        p for p in root.glob("wayland-*") if p.is_socket()
    ], children)
    require(re.fullmatch("wayland-[0-9]+", display.name), "unexpected display")
    require("Creating wayland backend" in read("river") and
            "initializing river version 0.5.2" in read("river"), "unexpected backend or version")
    nested = dict(base, WAYLAND_DISPLAY=display.name)
    debug = dict(nested, WAYLAND_DEBUG="client")
    with socket.socket(socket.AF_UNIX) as connection:
        connection.connect(str(display))
        start("wm", [RIVER / "target/debug/meridian-river"],
              dict(base, WAYLAND_DEBUG="client"), connection)
    wait_for("Meridian", lambda: "render_finish windows=0" in read("wm"), children)
    require("bound river_window_manager_v1 version=6" in read("wm"), "expected WM v6")

    received = logs / "terminal.input"
    start("foot", ["foot", "-S", "-f", "monospace:size=18", "-o",
                   "colors-dark.background=204080", "/usr/bin/python3", "-I", "-c",
                   READER, str(received)], debug)
    wait_for("raw terminal", lambda: received.exists() and "map id=1 " in read("wm"), children)

    def escape():
        subprocess.run(["wtype", "-s", "150", "-k", "Escape", "-s", "80"],
                       env=nested, cwd=root, timeout=4, check=True)

    def capture(name, color):
        path = logs / f"{name}.png"

        def painted():
            subprocess.run(["grim", str(path)], cwd=root, env=nested, timeout=4, check=True)
            with Image.open(path) as image:
                require(image.size == (1280, 720), "unexpected output")
                return image.convert("RGB").getpixel((320, 360)) == color

        wait_for(name, painted, children)

    escape()
    wait_for("positive control", lambda: received.read_bytes() == b"\x1b"
             and keys(read("foot")) >= 2, children)
    baseline = keys(read("foot"))
    capture("before", (32, 64, 128))

    def launch(writer):
        # A missing socket in the private runtime exercises an actual failed
        # swaylock startup. Never try another display or a fallback locker.
        env = dict(debug, WAYLAND_DISPLAY="absent") if case == "unavailable" else debug
        return start("swaylock", ["swaylock", "--ready-fd", str(writer), "--color", "26354a"],
                     env, pass_fds=(writer,))

    def acknowledged():
        # The WM dispatches on a separate connection. Allow its initial
        # notification to arrive, but never wait to reacquire a lost lock.
        if not gate.events:
            wait_for("River session notification", lambda: session_events(read("wm")), children)
        return (confirmed(read("swaylock"), read("wm"))
                and all(p.poll() is None for p in children.values()))

    def terminate():
        # Kill the *compositor* before releasing a live locker. Even on a
        # protocol failure there is no path back to an interactive session.
        river.kill()
        river.wait(timeout=4)

    def isolated():
        require(received.read_bytes() == b"\x1b" and keys(read("foot")) == baseline,
                "terminal received input after lock")

    def probe(stage):
        before = keys(read("swaylock"))
        escape()
        wait_for(f"locker received {stage} press and release",
                 lambda: keys(read("swaylock")) >= before + 2, children)
        isolated()
        require(all(p.poll() is None for p in children.values()), "client lost during probe")
        with (logs / "probes.txt").open("a") as stream:
            print(f"{stage} locker_keys={keys(read('swaylock')) - before} "
                  f"foot_keys={keys(read('foot')) - baseline}", file=stream)

    gate = Coordinator(launch, acknowledged, terminate)
    expected = ["lock-acknowledged", "simulated-sleep"]
    try:
        with gate:
            gate.lock()
            require(case != "unavailable", "missing display accepted")
            capture("locked", (38, 53, 74))
            probe("locked")
            gate.simulate_sleep()
            if case == "crash":
                gate.locker.kill()
                require(gate.locker.wait(timeout=3) == -signal.SIGKILL, "crash not induced")
            gate.simulate_resume()
            require(case == "normal", "resume accepted after locker loss")
            capture("resumed", (38, 53, 74))
            probe("resumed")
            gate.verify_locked()
            expected.extend(["simulated-resume-locked", "still-locked"])
    except LockFailure as error:
        if case == "normal":
            raise
        if case == "unavailable":
            expected = []
            require(gate.locker.wait(timeout=3) != 0, "startup failure not observed")
        (logs / "refusal.txt").write_text(f"{error}\n")
    finally:
        (logs / "events.txt").write_text("".join(f"{event}\n" for event in gate.events))

    require(gate.events == expected + ["session-terminated"], f"bad order {gate.events}")
    require(river.returncode == -signal.SIGKILL, "did not terminate live nested River")
    if case != "unavailable":
        children["foot"].wait(timeout=4)
        isolated()
        require(confirmed(read("swaylock"), read("wm")), "unexpected unlock or missing ack")
    print(case, *gate.events)


def main():
    require(RIVER == Path("/lab/meridian/river") and os.getuid() != 0,
            "use the disposable lab in run.sh")
    for case in ("normal", "unavailable", "crash"):
        logs = Path("/lab/evidence") / case
        logs.mkdir(mode=0o700)
        children = {}
        with tempfile.TemporaryDirectory(dir="/tmp", prefix="m08-") as directory:
            try:
                exercise(case, Path(directory), logs, children)
            finally:
                if "river" in children and children["river"].poll() is None:
                    children["river"].kill()
                    children["river"].wait(timeout=4)
                cleanup(children)
        require(not Path(directory).exists(), "private runtime survived")
    print("PASS nested lock and simulated sleep only")


if __name__ == "__main__":
    main()
