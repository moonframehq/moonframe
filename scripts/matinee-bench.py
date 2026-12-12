#!/usr/bin/env python3
"""Measure the Matinee window with controls visible and during a timeline drag.

Use the same script with each checkout's app folder, profiled host and engine.
Only the temporary profile's shell and driver are specific to the benchmark.
"""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

# Both players accept the same drag messages. The original bar seeks on every
# move. The floating bar moves the thumbnail and only seeks on release.
SHELL = """
return mod {
    window = { size = { width = 1920, height = 1080 } },
    subscribe = { "provider/engine", "provider/driver" },
    init = function() return { ready = false, preview = false } end,
    update = function(state, msg)
        if msg.topic == "provider/driver" then
            return state, { { to = "player", msg = msg.value } }
        elseif msg.topic == "provider/engine" and msg.value then
            local e = msg.value
            if not state.ready and e.state == "playing" and e.written > 0 then
                state.ready = true
                return state, { { to = "provider:driver", msg = "ready" } }
            elseif e.preview and not state.preview then
                state.preview = true
                return state, { { to = "provider:driver", msg = "preview" } }
            end
        end
    end,
    view = function() return ui.region "player" end,
}
"""


def drive():
    output = Path(os.environ["MATINEE_BENCH"])

    def mark(phase, event, **fields):
        with (output / "phases.jsonl").open("a") as log:
            line = dict(phase=phase, event=event, unix_ms=int(time.time() * 1000), **fields)
            print(json.dumps(line), file=log)

    def send(**fields):
        print(json.dumps(fields), flush=True)

    # The engine announces real playback before the warm-up. Leave a
    # frame-log interval on either side of each measurement.
    for line in sys.stdin:
        if json.loads(line).get("message") == "ready":
            break
    else:
        return
    time.sleep(4)
    mark("controls", "start")
    send(panel=True, phase="hover")
    time.sleep(4)
    mark("controls", "end")
    time.sleep(0.6)
    mark("drag", "start")
    start = time.monotonic()
    for index in range(120):
        x = 0.1 + 0.8 * index / 119
        send(scrub=True, phase="down" if index == 0 else "move", x=x, value=x * 20, duration=20)
        time.sleep(max(0, start + (index + 1) / 30 - time.monotonic()))
    mark("drag", "end", switches=120)
    time.sleep(0.6)
    send(scrub=True, phase="up", x=0.9, value=18, duration=20)
    (output / "done").touch()
    for line in sys.stdin:
        if json.loads(line).get("message") == "preview":
            (output / "preview").touch()


def bench():
    import tabbench

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--app", type=Path, default=tabbench.REPO / "examples/matinee")
    parser.add_argument("--foreground", action="store_true", help="bring the benchmark window forward")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="matinee-bench-")).resolve()
    print(f"Logs in {root}", file=sys.stderr)
    env = tabbench.isolated_env(root)
    clip = root / "film.mp4"
    subprocess.run([
        "ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=24",
        "-f", "lavfi", "-i", "sine=frequency=440", "-t", "20", "-c:v", "libx264",
        "-preset", "ultrafast", "-g", "24", "-c:a", "aac", clip,
    ], check=True)
    binary = args.binary.resolve()
    user = root / "user"
    tabbench.link_app(binary, user, env, args.app.resolve())
    profile = user / "profiles/matinee"
    (profile / "main.luau").write_text(SHELL)
    driver = profile / "providers/driver"
    driver.mkdir(parents=True)
    shutil.copyfile(__file__, driver / "run.py")
    (driver / "provider.toml").write_text(
        'command = ["python3", "-B", "run.py", "--drive"]\nkind = "process"\nstart = "always"\n'
    )
    engine = Path(env["XDG_CACHE_HOME"]) / "moonframe/matinee-engine/release/matinee-engine"
    engine.parent.mkdir(parents=True)
    shutil.copy(args.engine, engine)
    frames = root / "frames.jsonl"
    env.update(MATINEE_OPEN=str(clip), MATINEE_VOLUME="0", MATINEE_BENCH=str(root),
               MOONFRAME_FRAME_LOG=str(frames))
    command = [binary, "--user", user, "--profile", "matinee", "--release"]
    if not args.foreground:
        command.append("--background")
    with (root / "app.log").open("w") as log:
        app = subprocess.Popen(command, env=env, stdout=log, stderr=log)
        try:
            deadline = time.monotonic() + 40
            while not (root / "done").exists():
                if app.poll() is not None or time.monotonic() > deadline:
                    sys.exit(f"Playback driver did not finish. See {root}/app.log")
                time.sleep(0.1)
            time.sleep(0.5)
        finally:
            tabbench.stop(app)
    if not frames.exists():
        sys.exit("No frame log. Build the host with the profiler feature.")
    report = tabbench.summarize(tabbench.read_lines(root / "phases.jsonl"), tabbench.read_lines(frames), {})
    report["preview_received"] = (root / "preview").exists()
    print(json.dumps(report, indent=2))
    if report["warnings"] or any(not phase.get("frames") for phase in report["phases"]):
        sys.exit("Insufficient frames. Keep the window visible with --foreground or run in a VM.")
    if (args.app / "engine/src/preview.rs").exists() and not report["preview_received"]:
        sys.exit("The engine did not return a thumbnail.")


if __name__ == "__main__":
    if sys.argv[1:] == ["--drive"]:
        drive()
    else:
        bench()
