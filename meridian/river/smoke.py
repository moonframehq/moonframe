"""Run the nested two-terminal test without access to the caller's display."""
import os
import re
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def wait_for(description, predicate, processes):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        if result := predicate():
            return result
        for name, process in processes.items():
            if process.poll() is not None:
                raise RuntimeError(f"{name} exited {process.returncode} waiting for {description}")
        time.sleep(0.04)
    raise TimeoutError(description)


def cleanup(processes):
    for process in reversed(list(processes.values())):
        try:
            os.killpg(process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()


def run(binary, logs, root, processes, scenario):
    # Allowlist from scratch. No inherited display, session bus, config or socket.
    base = dict(PATH=os.environ["PATH"], HOME=str(root), XDG_RUNTIME_DIR=str(root),
                XDG_CONFIG_HOME=str(root), LANG="C.UTF-8")

    def start(name, args, env, stdin=subprocess.DEVNULL):
        with (logs / f"{name}.log").open("wb") as stream:
            processes[name] = subprocess.Popen(
                args, env=env, cwd=root, stdin=stdin, stdout=stream,
                stderr=subprocess.STDOUT, start_new_session=True)

    def read(name):
        return (logs / f"{name}.log").read_text(errors="replace")

    def finish(name):
        status = processes[name].wait(timeout=8)
        require(status == 0, f"{name} exited {status}")
        del processes[name]

    # Only River sees the parent. Its socket must be created in this new runtime.
    start("weston", ["weston", "--no-config", "--backend=headless", "--renderer=pixman",
                     "--shell=kiosk-shell.so", "--width=1280", "--height=720",
                     "--idle-time=0", "--socket=parent"], base)
    wait_for("Weston socket", (root / "parent").is_socket, processes)
    start("river", ["river", "-no-xwayland", "-log-level", "info"],
          dict(base, WAYLAND_DISPLAY="parent", WLR_BACKENDS="wayland", WLR_RENDERER="pixman"))

    def sockets():
        return [p.name for p in root.glob("wayland-*") if p.is_socket()]

    wait_for("River socket", sockets, processes)
    display, = sockets()
    require(re.fullmatch(r"wayland-[0-9]+", display), "invalid nested display")
    nested = dict(base, WAYLAND_DISPLAY=display)
    # Even with an available compositor, a plain launch cannot claim it.
    ambient = subprocess.run([binary], env=nested, stdin=subprocess.DEVNULL,
                             capture_output=True, timeout=3)
    require(ambient.returncode != 0 and not ambient.stdout, "accepted ambient display")
    options = ["--screens"] if scenario in ("foot", "gtk") else []
    if scenario == "sleeve":
        options = ["--screens", "--sleeve"]
    if scenario == "isolation":
        options = ["--studio-smoke"]
        unbound = subprocess.run([binary, *options], env=nested, stdin=subprocess.DEVNULL,
                                 capture_output=True, timeout=3)
        require(unbound.returncode != 0 and not unbound.stdout, "Studio accepted ambient display")
    with socket.socket(socket.AF_UNIX) as sock:
        sock.connect(str(root / display))
        env = dict(base, WAYLAND_DEBUG="client") if scenario else base
        start("wm", [binary, *options], env, sock)
    wait_for("first render", lambda: "output size=1280x720" in read("wm")
             and "render_finish windows=0" in read("wm"), processes)
    require("bound river_window_manager_v1 version=6" in read("wm"), "expected interface v6")

    # A second WM must be refused without disturbing the first.
    with socket.socket(socket.AF_UNIX) as sock:
        sock.connect(str(root / display))
        probe = subprocess.run([binary], env=base, stdin=sock, capture_output=True, timeout=3)
        (logs / "probe.log").write_bytes(probe.stdout + probe.stderr)
        require(probe.returncode != 0 and b"already has a window manager" in probe.stderr,
                "expected river_window_manager_v1.unavailable")

    def terminal(name, color, app_id=None):
        start(name, ["foot", "-S", "-d", "info", "-a", app_id or name, "-f", "monospace:size=18",
                     "-o", "pad=16x16", "-o", f"colors-dark.background={color}",
                     "sh", "-c", f"echo Meridian {name}; while read -r line; do "
                     f'echo "$line" >> {name}.input; test "$line" = quit && break; done'],
              dict(nested, WAYLAND_DEBUG="client"))

    def capture(name, colors=None):
        path = logs / f"{name}.png"

        def matches():
            subprocess.run(["grim", str(path)], check=True, env=nested, timeout=3)
            with Image.open(path) as image:
                width, height = image.size
                require((width, height) == (1280, 720), "unexpected capture size")
                rgb = image.convert("RGB")
                actual = [rgb.getpixel((width * i // 4, height // 2))
                          for i in (1, 3)]
                if colors is None or actual == colors:
                    print(f"{name} samples={actual}")
                    return actual
                return None

        return wait_for(f"{name} pixels {colors}", matches, processes)

    def send(name, line):
        subprocess.run(["wtype", "-s", "150", line, "-k", "Return"], env=nested,
                       check=True, timeout=3)
        path = root / f"{name}.input"
        wait_for(f"{name} receives {line}",
                 lambda: path.exists() and line in path.read_text().splitlines(), {})
        print(f"input {line} -> {name}")

    if scenario:
        if scenario == "sleeve":
            from sleeve_smoke import exercise
            exercise(binary, nested, logs, root, start, finish, read, terminal, send, processes)
        elif scenario == "isolation":
            from isolation import exercise
            exercise(nested, logs, root, start, finish, read, terminal, send, capture, processes)
        else:
            from motion import exercise
            exercise(scenario, nested, logs, start, finish, read, terminal, send, processes)
        require("finished" in read("wm").splitlines(), "missing stop handshake")
        require("initializing river version 0.5.2" in read("river"), "expected River 0.5.2")
        require("Creating wayland backend" in read("river"), "River did not nest")
        require("error" not in read("river").lower(), "River reported an error")
        return

    blue, green = (32, 64, 128), (32, 112, 80)
    empty = capture("empty")
    require(not {blue, green}.intersection(empty), "ambiguous background")
    terminal("one", "204080")
    wait_for("first map", lambda: "map id=1 " in read("wm"), processes)
    capture("single", [blue, blue])
    send("one", "first")
    terminal("two", "207050")
    wait_for("second map", lambda: "map id=2 " in read("wm"), processes)
    send("two", "second")
    capture("pair", [blue, green])
    send("two", "quit")
    finish("two")
    wait_for("second close", lambda: "closed id=2 mapped=true" in read("wm"), processes)
    send("one", "restored")
    capture("restored", [blue, blue])
    send("one", "quit")
    finish("one")
    finish("wm")
    capture("unmapped", empty)
    for name, lines in [("one", ["first", "restored", "quit"]), ("two", ["second", "quit"])]:
        received = (root / f"{name}.input").read_text().splitlines()
        require(received == lines, f"{name} received {received}")
        caps = re.findall(r"xdg_toplevel[#@]\d+\.wm_capabilities\(array\[(\d+)\]\)", read(name))
        require(set(caps) == {"0"}, f"{name} expected only empty WM capabilities, got {caps}")
        (logs / f"{name}.input").write_text("\n".join(received) + "\n")
        require(re.search(r"wl_keyboard[#@]\d+\.enter", read(name)), f"no keyboard enter for {name}")
        require(re.search(r"xdg_toplevel[#@]\d+\.destroy", read(name)), f"no destroy for {name}")
    trace = read("wm")
    print(trace)
    for event in (
        "new id=1", "propose id=1 size=1280x720", "focus id=1",
        "manage_finish windows=1", "map id=1 at=0,0", "render_finish windows=1",
        "new id=2", "propose id=1 size=640x720", "propose id=2 size=640x720",
        "focus id=2", "manage_finish windows=2", "map id=2 at=640,0",
        "clip=640x720", "render_finish windows=2", "closed id=2 mapped=true",
        "propose id=1 size=1280x720", "focus id=1", "render_finish windows=1",
        "closed id=1 mapped=true", "focus cleared", "manage_finish windows=0",
        "render_finish windows=0", "stop", "finished",
    ):
        _, found, trace = trace.partition(event)
        require(found, f"missing or out-of-order WM event {event}")
    require("initializing river version 0.5.2" in read("river"), "expected River 0.5.2")
    require("Creating wayland backend" in read("river"), "River did not nest")
    require("error" not in read("river").lower(), "River reported an error")


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    scenario = sys.argv[3] if len(sys.argv) > 3 else None
    require(scenario in (None, "foot", "gtk", "bench", "isolation", "sleeve"), "unknown scenario")
    logs = Path(sys.argv[2]).resolve()
    logs.mkdir(mode=0o700, parents=True, exist_ok=False)

    def terminate(*_):
        raise SystemExit(128 + signal.SIGTERM)

    signal.signal(signal.SIGTERM, terminate)
    processes = {}
    with tempfile.TemporaryDirectory(prefix="meridian-m03-", dir="/tmp") as directory:
        try:
            run(binary, logs, Path(directory), processes, scenario)
        finally:
            cleanup(processes)
    require(not Path(directory).exists(), "runtime directory survived cleanup")
    print(f"PASS nested session cleaned up, evidence in {logs}")


if __name__ == "__main__":
    main()
