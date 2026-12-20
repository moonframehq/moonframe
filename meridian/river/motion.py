"""Drive the nested compositor through actual virtual input devices."""
import os
import re
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image

from smoke import require, wait_for


def benchmark(trace, marker):
    # wayland-client's debug clock is milliseconds. Exclude unrelated renders.
    samples = []
    start = None
    for line in trace.splitlines():
        # The Rust trace pads short millisecond timestamps with spaces.
        match = re.match(r"\[ *([0-9]+(?:\.[0-9]+)?)\]\[rs\]", line)
        if match:
            now = float(match[1])
            if marker in line:
                start = now
            elif ".render_finish(" in line and start is not None:
                if now >= start:
                    samples.append(now - start)
                start = None
    require(len(samples) >= 90, f"only {len(samples)} benchmark events")
    samples.sort()
    times = [round(samples[(len(samples) - 1) * p // 100], 3) for p in (50, 95, 99)]
    print(f"{marker} to render_finish n={len(samples)} p50/95/99 ms={times} "
          f"over 8.33ms={sum(t > 8.33 for t in samples)}")


def exercise(scenario, nested, logs, start, finish, read, terminal, send, processes):
    driver = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve() / "pointer"
    start("pointer", [driver], nested, subprocess.PIPE)
    pipe = processes["pointer"].stdin

    def point(x=0, y=0, button=0, down=0):
        pipe.write(f"{x} {y} {button} {down}\n".encode())
        pipe.flush()
        time.sleep(0.06)

    def event(text):
        wait_for(text, lambda: text in read("wm"), processes)

    def button(code, down):
        point(button=code, down=int(down))

    def pull():
        # River needs a current keyboard for modifier matching, even for
        # unmodified buttons. A previous one-shot wtype may have disconnected.
        if "keyboard" in processes:
            processes["keyboard"].terminate()
            processes["keyboard"].wait(timeout=3)
            del processes["keyboard"]
        start("keyboard", ["wtype", "-k", "Shift_L", "-s", "60000"], nested)
        count = read("wm").count("pull start")
        point(480, 48)
        button(274, True)
        wait_for("pull start", lambda: read("wm").count("pull start") > count, processes)

    def release():
        count = read("wm").count("pull end")
        button(274, False)
        wait_for("pull end", lambda: read("wm").count("pull end") > count, processes)

    def capture(name, samples):
        path = logs / f"{name}.png"

        def matches():
            subprocess.run(["grim", str(path)], check=True, env=nested, timeout=3)
            with Image.open(path) as image:
                require(image.size == (1280, 720), f"capture size {image.size}")
                rgb = image.convert("RGB")
                return all(rgb.getpixel(pos) == color for pos, color in samples.items())

        wait_for(name, matches, processes)
        print(f"{name} verified {samples}", flush=True)

    blue, green = (32, 64, 128), (32, 112, 80)
    if scenario == "gtk":
        output = subprocess.check_output(["wlr-randr"], env=nested, text=True, timeout=3).split()[0]
        subprocess.run(["wlr-randr", "--output", output, "--scale", "2"], env=nested,
                       check=True, timeout=3)
        event("output size=640x360")

        def key(name):
            subprocess.run(["wtype", "-k", name], env=nested, check=True, timeout=3)

        def client(name):
            start(name, [sys.executable, str(Path(__file__).with_name("client.py").resolve()), name],
                  dict(nested, WAYLAND_DEBUG="client", GDK_BACKEND="wayland"))

        client("Artwork")
        event("map id=1 ")
        capture("scaled", {(760, 200): blue})
        key("f")
        event("decline fullscreen id=1")
        client("Studio")
        event("propose id=2 ")
        pull()
        point(780, 360)
        release()
        capture("scaled-park", {(760, 240): green, (760, 400): blue})
        point(160, 120)
        button(272, True)
        button(272, False)
        event("focus id=2")
        button(272, True)
        point(240, 148)
        point(240, 190)
        point(240, 430)
        point(240, 490)
        button(272, False)
        wait_for("drop", lambda: "drop Nightfall" in read("Artwork"), processes)
        require(read("Artwork").splitlines().count("drop Nightfall at 120,89") == 1,
                "wrong scaled target or duplicate drop")
        require(".set_fullscreen(" in read("Artwork") and ".fullscreen(" not in read("wm"),
                "expected an ungranted fullscreen request")
        require(".start_drag(" in read("Studio") and ".drop()" in read("Artwork"),
                "missing data-device transfer")
        capture("drop", {(760, 240): green, (760, 400): blue})
        point(180, 260)
        button(273, True)
        button(273, False)
        wait_for("popup", lambda: "get_popup" in read("Studio"), processes)
        # River 0.5.2 draws the popup past the clip, into Artwork.
        capture("popup", {(760, 400): blue, (210, 360): (255, 255, 255)})
        point(250, 342)
        button(272, True)
        button(272, False)
        wait_for("popup input beyond clip", lambda: "selected Properties" in read("Studio"), processes)
        point(200, 120)
        button(272, True)
        button(272, False)
        key("q")
        finish("Studio")
        event("closed id=2")
        key("q")
        finish("Artwork")
        finish("wm")
        return

    terminal("Artwork", "204080")
    event("map id=1 ")
    send("Artwork", "Front screen")
    terminal("Studio", "207050")
    event("propose id=2 ")
    if scenario == "bench":
        event("map id=2 ")
        for i in range(100):
            point(300 if i % 2 == 0 else 900, 200)
            button(272, True)
            button(272, False)
        benchmark(read("wm"), ".window_interaction,")
        send("Studio", "quit")
        finish("Studio")
        event("closed id=2")
        send("Artwork", "quit")
        finish("Artwork")
        finish("wm")
        return

    capture("covered", {(760, 200): blue})
    pull()
    for y in range(110, 610, 5):
        point(480, y)
    benchmark(read("wm"), ".op_delta,")
    point(480, 480)
    capture("down", {(760, 400): green, (760, 460): blue})
    point(480, 290)
    capture("reverse", {(760, 200): green, (760, 300): blue})
    point(320, 480)
    release()
    capture("cancel", {(760, 200): blue})
    pull()
    point(640, 360)
    release()
    capture("park", {(760, 200): green, (760, 400): blue})
    point(400, 120)
    button(272, True)
    button(272, False)
    event("focus id=2")
    send("Studio", "Received input on exposed screen")
    capture("pull", {(760, 311): green, (760, 312): (170, 170, 170), (760, 338): blue})
    trace = read("wm").split("pull start", 1)[1]
    require(".propose_dimensions(" not in trace, "resized clients during motion")
    for height in (312, 408):
        require(f".set_clip_box(0, 0, 1280, {height})" in trace, "missing seam clip")
    require(".hide()" in trace, "covered window was left active")
    require("get_subsurface" in read("Artwork"), "no foot decorations")
    require(".button(" in read("Studio") and ".enter(" in read("Studio"), "missing click")
    pull()
    point(480, 240)
    release()
    capture("rotated", {(760, 400): green})
    # Lose the front client while the pointer operation is still live.
    pull()
    point(480, 300)
    capture("closing", {(760, 150): blue, (760, 380): green})
    send("Studio", "quit")
    finish("Studio")
    event("closed id=2")
    button(274, False)
    capture("survivor", {(760, 150): blue, (760, 380): blue})
    require(".op_end()" in read("wm").split("closed id=2", 1)[1], "stuck pointer grab")
    send("Artwork", "quit")
    finish("Artwork")
    finish("wm")
