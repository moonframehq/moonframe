"""Exercise real River replacement and loss in separate private sessions."""
import os
import re
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

from supervisor import Supervisor

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from smoke import cleanup, require, wait_for

COLORS = {"blue": (32, 64, 128), "green": (32, 112, 80)}


class Lab:
    def __init__(self, binary, root, logs):
        self.binary = binary
        self.root = root
        self.logs = logs
        self.children = {}
        self.env = dict(PATH=os.environ["PATH"], HOME=str(root), XDG_RUNTIME_DIR=str(root),
                        XDG_CONFIG_HOME=str(root), LANG="C.UTF-8")

    def start(self, name, args, **env):
        with (self.logs / f"{name}.log").open("xb") as stream:
            child = subprocess.Popen(
                args, env=dict(self.env, **env), cwd=self.root, stdin=subprocess.DEVNULL,
                stdout=stream, stderr=subprocess.STDOUT, start_new_session=True)
            self.children[name] = child
            return child

    def read(self, name):
        return (self.logs / f"{name}.log").read_text(errors="replace")

    def wait(self, label, predicate):
        return wait_for(label, predicate, self.children)

    def session(self):
        self.start("weston", ["weston", "--no-config", "--backend=headless",
                             "--renderer=pixman", "--shell=kiosk-shell.so", "--width=1280",
                             "--height=720", "--idle-time=0", "--socket=parent"])
        self.wait("parent display", (self.root / "parent").is_socket)
        river = self.start("river", ["river", "-no-xwayland", "-log-level", "info"],
                           WAYLAND_DISPLAY="parent", WLR_BACKENDS="wayland",
                           WLR_RENDERER="pixman")
        display, = self.wait("nested display", lambda: [
            p for p in self.root.glob("wayland-*") if p.is_socket()])
        require(re.fullmatch(r"wayland-[0-9]+", display.name), "unexpected socket name")
        self.env["WAYLAND_DISPLAY"] = display.name
        trace = self.read("river")
        require("initializing river version 0.5.2" in trace and "Creating wayland backend" in trace,
                "expected nested River 0.5.2")
        return Supervisor(self.binary, river, display, self.logs, debug=True)

    def ready(self, manager, number, windows):
        def rendered():
            require(manager.result is None, f"WM stopped early: {manager.result}")
            gen = manager.current
            if gen and gen.number == number:
                trace = gen.log.read_text(errors="replace")
                if (f"render_finish windows={windows}" in trace and
                        (not windows or f"map id={windows} " in trace) and
                        "output size=1280x720" in trace and
                        "bound river_window_manager_v1 version=6" in trace):
                    return gen
            return None

        return self.wait(f"WM {number} managing {windows} window(s)", rendered)

    def terminal(self, name):
        color = bytes(COLORS[name]).hex()
        self.start(name, [
            "foot", "-S", "-d", "info", "-a", "studio", "-f", "monospace:size=18",
            "-o", "pad=16x16", "-o", f"colors-dark.background={color}",
            "sh", "-c", 'echo "Meridian $1"; while read -r line; do '
            'echo "$line" >> "$1.input"; test "$line" = quit && break; done', "sh", name,
        ], WAYLAND_DEBUG="client")

    def type(self, name, text, expected):
        subprocess.run(["wtype", "-s", "150", text, "-k", "Return"], env=self.env,
                       check=True, timeout=3)
        path = self.root / f"{name}.input"
        wait_for(f"{name} receives {text}",
                 lambda: path.exists() and path.read_text().splitlines() == expected, {})
        (self.logs / path.name).write_bytes(path.read_bytes())

    def click(self, gen, column):
        offset = gen.log.stat().st_size
        driver = self.binary.parent.parent / "pointer"
        commands = f"{column * 640 + 300} 200 0 0\n0 0 272 1\n0 0 272 0\n"
        subprocess.run([driver], input=commands, text=True, env=self.env, timeout=3, check=True)
        self.wait("new seat interaction and focus", lambda: re.search(
            rf"\.window_interaction,.*focus id={column + 1}\b.*render_finish windows=2",
            gen.log.read_bytes()[offset:].decode(errors="replace"), re.DOTALL))

    def capture(self, name, pair=True):
        path = self.logs / f"{name}.png"

        def sample():
            subprocess.run(["grim", str(path)], env=self.env, check=True, timeout=3)
            with Image.open(path) as image:
                require(image.size == (1280, 720), "unexpected output")
                rgb = image.convert("RGB")
                pixels = [rgb.getpixel((x, 360)) for x in (320, 960)]
            if pair and set(pixels) == set(COLORS.values()):
                return [next(k for k, v in COLORS.items() if v == p) for p in pixels]
            if not pair and pixels == [COLORS["blue"]] * 2:
                return ["blue"]

        return self.wait(f"{name} retained pixels", sample)

    def close(self, name, lines):
        self.type(name, "quit", lines + ["quit"])
        require(self.children[name].wait(timeout=5) == 0, f"unclean {name} exit")
        del self.children[name]
        trace = self.read(name)
        require(trace.count('.set_app_id("studio")') >= 1, "missing duplicate app id")
        require(trace.count(".get_toplevel(") == 1, f"{name} recreated toplevel")

    def recover(self, manager):
        old = self.ready(manager, 1, 0)
        self.terminal("blue")
        self.ready(manager, 1, 1)
        self.type("blue", "first", ["first"])
        self.terminal("green")
        self.ready(manager, 1, 2)
        self.type("green", "second", ["second"])
        require(self.capture("before") == ["blue", "green"], "unexpected initial order")
        self.click(old, 0)
        self.type("blue", "before", ["first", "before"])
        start = time.monotonic()
        require(manager.terminate(old), "lost original WM")
        fresh = self.ready(manager, 2, 2)
        elapsed = (time.monotonic() - start) * 1000
        require(not manager.terminate(old) and manager.current is fresh, "stale restart accepted")
        require("retired=1 status=-9" in self.read("supervisor"), "WM did not die by SIGKILL")
        trace = fresh.log.read_text(errors="replace")
        for index in (1, 2):
            require(f"new id={index}\n" in trace, "missing fresh enumeration")
            require(f"map id={index} at={(index - 1) * 640},0" in trace,
                    "missing replacement tile")
        # Do not assume River repeats its enumeration order. Identify tiles
        # only in this test, by sampling the independent terminal backgrounds.
        order = self.capture("recovered")
        self.click(fresh, order.index("blue"))
        self.type("blue", "again", ["first", "before", "again"])
        self.click(fresh, order.index("green"))
        self.type("green", "after", ["second", "after"])
        self.capture("input")
        self.close("green", ["second", "after"])
        self.wait("surviving tile", lambda: "render_finish windows=1" in self.read("wm-2"))
        self.capture("survivor", pair=False)
        self.type("blue", "alone", ["first", "before", "again", "alone"])
        self.close("blue", ["first", "before", "again", "alone"])
        self.wait("normal WM exit", lambda: manager.result)
        require(manager.result == "finished" and manager.current is None, "unexpected restart")
        require("finished" in fresh.log.read_text().splitlines(), "no stop handshake")
        print(f"WM {old.pid} -> {fresh.pid}, first observed two-window render {elapsed:.1f} ms, "
              f"order={order}, stale restart rejected, both terminals retained")

    def exhaust(self, manager):
        for number in range(1, len(manager.delays) + 2):
            gen = self.ready(manager, number, 0)
            require(manager.terminate(gen), "failed to kill WM")
        self.wait("retry limit", lambda: manager.result)
        require(manager.result == "exhausted" and manager.current is None, "retry loop")
        require(self.children["river"].poll() is None, "WM crashes killed River")

    def lose_compositor(self, manager):
        gen = self.ready(manager, 1, 0)
        self.terminal("blue")
        self.ready(manager, 1, 1)
        self.type("blue", "connected", ["connected"])
        river = self.children["river"]
        river.kill()
        require(river.wait(timeout=3) == -signal.SIGKILL, "River unexpectedly exited")
        del self.children["river"]
        wait_for("session loss", lambda: manager.result, {})
        require(manager.result == "compositor-lost" and manager.current is None,
                "compositor loss treated as a WM crash")
        require(not manager.terminate(gen), "retained manager handle after compositor loss")
        require(self.read("supervisor").count("launch=") == 1, "reconnected after River exit")
        print(f"River lost, client status at detection={self.children['blue'].poll()}")


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    evidence = Path(sys.argv[2]).resolve(strict=True)

    def terminate(*_):
        raise SystemExit(143)

    signal.signal(signal.SIGTERM, terminate)
    for exercise in (Lab.recover, Lab.exhaust, Lab.lose_compositor):
        logs = evidence / exercise.__name__
        logs.mkdir(mode=0o700)
        with tempfile.TemporaryDirectory(prefix="m08-", dir="/tmp") as directory:
            lab = Lab(binary, Path(directory), logs)
            try:
                with lab.session() as manager:
                    exercise(lab, manager)
            finally:
                cleanup(lab.children)
        require(not Path(directory).exists(), "runtime survived shutdown")
        require(all(p.poll() is not None for p in lab.children.values()), "child survived cleanup")
        print(f"PASS {exercise.__name__}, private session cleaned up")


if __name__ == "__main__":
    main()
