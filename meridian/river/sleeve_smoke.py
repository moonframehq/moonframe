"""Real virtual input, real wl_data_device transfer, checked host effects."""
import json
import os
import signal
import socket
import subprocess
import time
from pathlib import Path

from PIL import Image

from smoke import require, wait_for


def exercise(binary, nested, logs, root, start, finish, read, terminal, send, processes):
    here = Path(__file__).resolve().parent
    driver = Path(os.environ.get("CARGO_TARGET_DIR") or "target").resolve() / "pointer"
    start("pointer", [driver], nested, subprocess.PIPE)
    host = "host"
    wm = "wm"
    seam = 232
    original = root / "original.txt"
    original.write_text("")
    note = "sea glass"

    def write(name, line):
        pipe = processes[name].stdin
        pipe.write((line + "\n").encode())
        pipe.flush()

    def point(x=0, y=0, button=0, down=0):
        write("pointer", f"{x} {y} {button} {down}")
        time.sleep(.09)

    def click(x, y):
        point(x, y)
        point(button=272, down=1)
        point(button=272)

    def event(name, marker):
        wait_for(marker, lambda: marker in read(name), processes)

    def views(role):
        return [json.loads(line.split(" view ", 1)[1]) for line in read(host).splitlines()
                if line.startswith(role + " view ") and line.endswith("]")]

    def view(role, *expected):
        def matches():
            states = views(role)
            return states and all(item in (states[-1][0] + states[-1][1] + [states[-1][2]])
                                  for item in expected)
        wait_for(f"{role} {expected}", matches, processes)

    def text(value):
        subprocess.run(["wtype", "-s", "100", value], env=nested, timeout=3, check=True)

    def capture(name):
        path = logs / f"{name}.png"

        def matches():
            subprocess.run(["grim", str(path)], env=nested, timeout=3, check=True)
            with Image.open(path) as shot:
                image = shot.convert("RGB")
                require(image.size == (1280, 720), "bad image size")
                return (image.getpixel((15, 15)) == (20, 40, 50)
                        and image.getpixel((15, seam+15)) == (244, 236, 218)
                        and image.getpixel((1200, 650)) == (29, 36, 44)
                        and image.getpixel((65, seam+315)) == (18, 49, 63))

        time.sleep(.15)
        wait_for(name, matches, processes)

    def pull():
        # A connected keyboard is needed for River's pointer binding.
        if "keyboard" in processes:
            processes["keyboard"].terminate()
            processes.pop("keyboard").wait(timeout=3)
        start("keyboard", ["wtype", "-k", "Shift_L", "-s", "60000"], nested)
        count = read(wm).count("pull start")
        point(480, 48)
        point(button=274, down=1)
        wait_for("grab", lambda: read(wm).count("pull start") > count, processes)
        point(740, 48 + seam)
        point(button=274)
        wait_for("park", lambda: read(wm).count(f"pull end offset={seam}") > count, processes)

    def launch(restoring=False):
        args = [binary.with_name("sleeve"), here]
        start(host, args + (["restore"] if restoring else []), nested, subprocess.PIPE)
        event(wm, "map id=1 ")
        write(host, "studio")
        event(wm, "propose id=2 ")
        terminal("Console", "1d242c")
        event(wm, "map id=3 ")
        event(wm, "propose id=1 size=640x720")
        pull()
        event(wm, "map id=2 ")

    def stop():
        click(940, 520)
        send("Console", "quit")
        finish("Console")
        write(host, "quit")
        finish(host)
        finish(wm)

    def drag(cancel):
        point(130, 106)
        point(button=272, down=1)
        point(178, 110)
        point(195, 155)
        point(208, 285)
        point(209, 390)
        if cancel:
            # Leave the accepting target and release over the source.
            point(209, 140)
            point(305, 124)
        point(button=272)

    launch()
    capture("cabinet")
    click(920, 510)
    send("Console", "before")
    click(400, seam+294)
    text(note)
    view("artwork", note)
    boundary = len(read(wm))
    click(900, 107)
    view("studio", "cancel")
    drag(True)
    event(host, "cancel no grant")
    view("studio", "Cancelled   /   Drag again")
    require("start audio/wav" not in read(host) and "ticket received" not in read(host),
            "cancel started playback")
    capture("cancelled")
    drag(False)
    view("artwork", note, "pause", "Tidal Light")
    view("studio", "pause")
    require("focus id=2" not in read(wm)[boundary:], "borrow stole editor focus")
    text(" dusk")
    note += " dusk"
    view("artwork", note)
    capture("linked")
    click(392, seam+174)
    view("studio", "resume")
    click(1040, 110)
    view("artwork", "resume", "00:12  /  00:24")
    click(90, seam+386)
    view("artwork", "preview", "approve")
    capture("review")
    click(90, seam+386)
    view("artwork", "approved", "undo")
    click(540, seam+174)
    view("studio", "00:06  /  00:24")
    text(" mix")
    note += " mix"
    view("artwork", note)
    click(90, seam+386)
    view("artwork", note, "original", "00:06  /  00:24")
    click(388, seam+216)
    view("artwork", "show")
    before = len(views("artwork"))
    click(900, 108)
    view("studio", "pause")
    click(1040, 108)
    view("studio", "00:12  /  00:24")
    require(len(views("artwork")) == before, "hidden player received a view")
    click(394, seam+174)
    view("artwork", "pause", "00:12  /  00:24")
    click(546, seam+216)
    view("artwork", "detach")
    view("studio", "pause")
    click(394, seam+174)
    view("artwork", "pause")
    original.write_text("outside edit")
    click(390, seam+383)
    view("artwork", "conflict", note, "copy")
    capture("conflict")
    click(390, seam+383)
    view("artwork", "saved", note)
    for path, expected in [(original, "outside edit"), (root / "copy.txt", note)]:
        require(path.read_text() == expected, f"lost {path.name}")
        (logs / path.name).write_text(expected)

    click(920, 510)
    write(host, "kill")
    event(wm, "closed id=2 ")
    event(host, "replacement old=stale mounts=revoked fresh=denied")
    event(wm, "propose id=4 ")
    send("Console", "after")
    view("artwork", note, "Permission required")
    view("studio", "choose")
    pull()
    event(wm, "map id=4 ")
    capture("replacement")
    trace = read(host)
    require(trace.count(".start_drag(") == 2 and ".drop()" in trace
            and trace.count("ticket received") == trace.count("start audio/wav") == 1
            and "seek frame=48000" in trace and "seek frame=96000" in trace,
            "missing protocol or command evidence")
    stop()
    lines = (root / "Console.input").read_text()
    require(lines.splitlines() == ["before", "after", "quit"], "ordinary input lost")
    (logs / "Console.input").write_text(lines)
    (root / "Console.input").unlink()
    (logs / "Console.log").rename(logs / "first-console.log")

    # Fresh WM, worker, VMs, client sockets, registry and player on the same River.
    host, wm = "restored", "second-wm"
    with socket.socket(socket.AF_UNIX) as sock:
        sock.connect(str(root / nested["WAYLAND_DISPLAY"]))
        base = {k: v for k, v in nested.items() if k != "WAYLAND_DISPLAY"}
        start(wm, [binary, "--screens", "--sleeve"], base, sock)
    event(wm, "render_finish windows=0")
    launch(True)
    view("artwork", "restored", note, "Permission required")
    view("studio", "cancel")
    capture("restored")

    # Inspect the actual GTK entry alongside the Luau input value. Reload
    # follows a conflict, then both clean refreshes have the same status.
    def field(expected):
        states = views("artwork")
        return states and states[-1][2:] == [expected, expected]

    def append(value):
        click(586, seam+294)
        subprocess.run(["wtype", "-k", "End"], env=nested, timeout=3, check=True)
        text(value)

    copy = root / "copy.txt"
    append("x")
    wait_for("edit restored note", lambda: field(note + "x"), processes)
    copy.write_text("reload text")
    click(390, seam+383)
    view("artwork", "conflict", "reload")
    click(540, seam+383)
    wait_for("reload field", lambda: field("reload text"), processes)
    for contents in ("first", "second"):
        copy.write_text(contents)
        click(390, seam+383)
        view("artwork", "current", contents)
        wait_for("refresh field", lambda: field(contents), processes)

    # Queue a check and a newer edit behind the stopped worker. GTK must
    # preserve the keystroke even in the intermediate file response.
    worker = processes[host]
    copy.write_text("third")
    worker.send_signal(signal.SIGSTOP)
    try:
        status = Path(f"/proc/{worker.pid}/status")
        wait_for("worker stopped", lambda: "State:\tT" in status.read_text(), processes)
        click(390, seam+383)
        offset = len(read(host))
        append("z")
        wait_for("queued edit", lambda: "artwork edit sent" in read(host)[offset:], processes)
    finally:
        worker.send_signal(signal.SIGCONT)
    wait_for("newer local text", lambda: field("secondz"), processes)
    require(any(state[2:] == ["third", "secondz"] for state in views("artwork")),
            "file reply clobbered a pending edit")

    copy.write_text("another conflict")
    click(390, seam+383)
    view("artwork", "conflict", "copy")
    click(390, seam+383)
    view("artwork", "saved", "secondz")
    require(copy.read_text() == "another conflict" and
            (root / "copy-2.txt").read_text() == "secondz", "second Keep both lost data")
    (logs / "copy-2.txt").write_text((root / "copy-2.txt").read_text())
    stop()
    require("start audio/wav" not in read(host) and "finished" in read(wm), "silent restore failed")
    print("PASS sleeve cancel, single WAV, linked transport, undo, conflict, restart", flush=True)
