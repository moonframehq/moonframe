#!/usr/bin/env python3
"""Two-window stall independence benchmark on physical Apple Silicon hardware.

Launches a single Moonframe process with two real OS windows:
  - Window A (main): subscribes to a fast producer (`fast`, ~80 Hz) and renders
    an active spinner + live sequence counter.
  - Window B (mod window opened via `app:window`): subscribes to a producer
    (`stalled`) that publishes an initial state (`seq=1`), stalls completely
    for `--stall-seconds` (blocking with zero output), then resumes (`seq=2`).

Records BOTH:
  1. Per-CAMetalLayer Metal acquisition/commit/`MTLDrawable.presentedTime`
     cadence via `present_probe.m` (live hardware scanout when unlocked).
  2. Live host/Luau view-render delivery timestamps (`[shell] win_a_view` and
     `[stalled] win_b_view`), proving Window A continues receiving and
     rendering live frames throughout Window B's producer stall even if macOS
     WindowServer suppresses Metal scanout while the screen is locked.
"""

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
sys.path.insert(0, str(HERE))

import run_physical_bench as bench  # noqa: E402

MAIN_LUAU = """return mod {
    init = function()
        return { opened = true }, {
            { to = "app:window", msg = { open = "stalled", size = { width = 360, height = 220 } } },
        }
    end,
    view = function(_, app)
        local fast = app.fast
        local seq = if fast and fast.seq then tostring(fast.seq) else "0"
        local t_ns = if fast and fast.t_ns then tostring(fast.t_ns) else "0"
        log("win_a_view", seq, t_ns)
        return ui.column {
            grow = true,
            gap = "small",
            ui.icon { "loader", spin = true },
            ui.text { "Window A live tick: " .. seq },
        }
    end,
}
"""

STALLED_MOD_LUAU = """return mod {
    title = "Window B (Stalled Producer)",
    window = { size = { width = 360, height = 220 } },
    view = function(_, app)
        local s = app.stalled
        local phase = if s and s.phase then tostring(s.phase) else "waiting"
        local seq = if s and s.seq then tostring(s.seq) else "0"
        local t_ns = if s and s.t_ns then tostring(s.t_ns) else "0"
        log("win_b_view", seq, phase, t_ns)
        return ui.column {
            grow = true,
            gap = "small",
            ui.text { "Window B phase: " .. phase .. " (#" .. seq .. ")" },
        }
    end,
}
"""

FAST_PROVIDER_PY = """#!/usr/bin/env python3
import json
import time

seq = 0
while True:
    seq += 1
    print(json.dumps({"seq": seq, "t_ns": time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)}), flush=True)
    time.sleep(0.012)
"""

STALLED_PROVIDER_PY = """#!/usr/bin/env python3
import json
import os
import time
from pathlib import Path

stall_s = float(os.environ.get("MF_STALL_SECONDS", "1.6"))
marker_path = Path(os.environ["MF_STALL_MARKER"])

def mono_ns() -> int:
    return time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)

print(json.dumps({"seq": 1, "phase": "initial", "t_ns": mono_ns()}), flush=True)
time.sleep(0.45)

t_start = mono_ns()
marker_path.write_text(json.dumps({"stall_start_ns": t_start}) + "\\n")
# Deliberately stall this producer completely (blocking sleep, zero output).
time.sleep(stall_s)
t_end = mono_ns()
marker_path.write_text(
    json.dumps({"stall_start_ns": t_start, "stall_end_ns": t_end}) + "\\n"
)

print(json.dumps({"seq": 2, "phase": "resumed", "t_ns": mono_ns()}), flush=True)
time.sleep(2.0)
"""

WIN_A_RE = re.compile(r"^\[shell\]\s+win_a_view\s+(\d+)\s+(\d+)\s*$")
WIN_B_RE = re.compile(r"^\[stalled\]\s+win_b_view\s+(\d+)\s+(\S+)\s+(\d+)\s*$")


def is_screen_locked() -> bool | None:
    out = subprocess.run(
        [
            "swift",
            "-e",
            'import CoreGraphics; let d = CGSessionCopyCurrentDictionary() as? [String: Any]; '
            'print(d?["CGSSessionScreenIsLocked"] ?? 0)',
        ],
        capture_output=True,
        text=True,
    ).stdout.strip()
    if out in ("1", "true", "True"):
        return True
    if out in ("0", "false", "False"):
        return False
    return None


def stage_two_window_app(root: Path) -> Path:
    app_dir = root / "app"
    (app_dir / "mods" / "stalled").mkdir(parents=True, exist_ok=True)
    (app_dir / "providers" / "fast").mkdir(parents=True, exist_ok=True)
    (app_dir / "providers" / "stalled").mkdir(parents=True, exist_ok=True)

    (app_dir / "main.luau").write_text(MAIN_LUAU)
    shutil.copy2(REPO / "app" / "style.luau", app_dir / "style.luau")
    (app_dir / "mods" / "stalled" / "main.luau").write_text(STALLED_MOD_LUAU)

    (app_dir / "providers" / "fast" / "provider.toml").write_text(
        'kind = "process"\npublish = "latest"\ncommand = ["python3", "-B", "fast.py"]\n'
    )
    (app_dir / "providers" / "fast" / "fast.py").write_text(FAST_PROVIDER_PY)

    (app_dir / "providers" / "stalled" / "provider.toml").write_text(
        'kind = "process"\npublish = "latest"\ncommand = ["python3", "-B", "stalled.py"]\n'
    )
    (app_dir / "providers" / "stalled" / "stalled.py").write_text(STALLED_PROVIDER_PY)
    return app_dir


def parse_layers(probe_log: Path) -> dict:
    parsed = bench.parse_probe_log(probe_log)
    cal = parsed["calibrate"]
    offset_ns = (cal["mono_mid_ns"] - cal["media_ns"]) if cal else 0

    frame_layer: dict[int, int] = {}
    for kind, seq, _t_ns, _a, b in parsed["events"]:
        if kind == "acquire" and seq > 0:
            frame_layer[seq] = b

    by_layer: dict[int, list[dict]] = {}
    for seq, f in sorted(parsed["frames"].items()):
        lid = frame_layer.get(seq, 0)
        entry = dict(f)
        entry["seq"] = seq
        if entry.get("presented_media_ns", 0) > 0 and cal:
            entry["presented_mono_ns"] = entry["presented_media_ns"] + offset_ns
        by_layer.setdefault(lid, []).append(entry)

    return {"calibrate": cal, "by_layer": by_layer, "total_frames": len(parsed["frames"])}


def parse_view_logs(app_log: Path, t_start: int | None, t_end: int | None) -> dict:
    a_events = []
    b_events = []
    if app_log.exists():
        for line in app_log.read_text(errors="replace").splitlines():
            line = line.strip()
            ma = WIN_A_RE.match(line)
            if ma:
                seq, t_ns = int(ma.group(1)), int(ma.group(2))
                if seq > 0 and t_ns > 0:
                    a_events.append((seq, t_ns))
                continue
            mb = WIN_B_RE.match(line)
            if mb:
                b_events.append((int(mb.group(1)), mb.group(2), int(mb.group(3))))

    a_during = [
        (seq, t_ns)
        for seq, t_ns in a_events
        if t_start and t_end and t_start <= t_ns <= t_end
    ]
    a_gaps_ms = [
        (a_during[i][1] - a_during[i - 1][1]) / 1e6
        for i in range(1, len(a_during))
        if a_during[i][1] > a_during[i - 1][1]
    ]
    b_phases = [phase for _, phase, _ in b_events]
    b_during = [
        (seq, phase, t_ns)
        for seq, phase, t_ns in b_events
        if t_start and t_end and t_start <= t_ns <= t_end
    ]
    return {
        "window_a_total_views": len(a_events),
        "window_a_views_during_stall": len(a_during),
        "window_a_view_gap_ms": bench.stats(a_gaps_ms),
        "window_b_total_views": len(b_events),
        "window_b_views_during_stall": len(b_during),
        "window_b_saw_initial": "initial" in b_phases,
        "window_b_saw_resumed": "resumed" in b_phases,
    }


def run_backend(
    backend: str,
    binary: Path,
    dylib: Path,
    out_dir: Path,
    stall_seconds: float,
    screen_locked: bool | None,
) -> dict:
    run_dir = out_dir / f"stall-{backend}"
    app_dir = stage_two_window_app(run_dir)
    user_dir = run_dir / "user"
    user_dir.mkdir(exist_ok=True)
    probe_log = run_dir / "present.log"
    app_log = run_dir / "app.log"
    marker = run_dir / "stall_window.json"

    env = dict(os.environ)
    env["DYLD_INSERT_LIBRARIES"] = str(dylib)
    env["MF_PRESENT_LOG"] = str(probe_log)
    env["MF_STALL_SECONDS"] = str(stall_seconds)
    env["MF_STALL_MARKER"] = str(marker)

    if backend == "rune":
        cmd = [str(binary), "--no-user"]
    else:
        cmd = [str(binary), "--user", str(user_dir), "--no-user", "--release", str(app_dir)]

    deadline = time.monotonic() + stall_seconds + 4.5
    with open(app_log, "w") as log:
        proc = subprocess.Popen(cmd, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=run_dir)
        try:
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    break
                if marker.exists():
                    try:
                        info = json.loads(marker.read_text())
                    except json.JSONDecodeError:
                        info = {}
                    if "stall_end_ns" in info:
                        time.sleep(0.45)
                        break
                time.sleep(0.05)
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()

    stall_info = json.loads(marker.read_text()) if marker.exists() else {}
    t_start = stall_info.get("stall_start_ns")
    t_end = stall_info.get("stall_end_ns")
    layers = parse_layers(probe_log)
    by_layer = layers["by_layer"]
    views = parse_view_logs(app_log, t_start, t_end)

    layer_summaries = {}
    for lid, frames in sorted(by_layer.items()):
        pos = [f for f in frames if "presented_mono_ns" in f]
        during = []
        after = []
        if t_start and t_end:
            during = [f for f in pos if t_start <= f["presented_mono_ns"] <= t_end]
            after = [f for f in pos if f["presented_mono_ns"] > t_end]
        deltas_ms = [
            (during[i]["presented_mono_ns"] - during[i - 1]["presented_mono_ns"]) / 1e6
            for i in range(1, len(during))
            if during[i]["presented_mono_ns"] > during[i - 1]["presented_mono_ns"]
        ]
        c2p_ms = [
            (f["presented_mono_ns"] - f["commit_before_ns"]) / 1e6
            for f in during
            if "commit_before_ns" in f
            and 0.0 <= (f["presented_mono_ns"] - f["commit_before_ns"]) / 1e6 < 200.0
        ]
        layer_summaries[lid] = {
            "total_acquires": len(frames),
            "total_positive_presents": len(pos),
            "presents_during_stall": len(during),
            "presents_after_stall": len(after),
            "during_inter_present_ms": bench.stats(deltas_ms),
            "during_commit_to_present_ms": bench.stats(c2p_ms),
        }

    ranked = sorted(
        layer_summaries.items(),
        key=lambda kv: kv[1]["presents_during_stall"],
        reverse=True,
    )
    win_a = ranked[0][1] if ranked else None
    win_b = ranked[1][1] if len(ranked) >= 2 else None

    stall_ms = round((t_end - t_start) / 1e6, 3) if (t_start and t_end) else None
    max_gap_metal = (
        win_a["during_inter_present_ms"]["max"]
        if win_a and win_a["during_inter_present_ms"]["max"] is not None
        else None
    )
    max_gap_view = views["window_a_view_gap_ms"]["max"]
    threshold_ms = stall_seconds * 1000.0 * 0.25

    metal_independent = bool(
        stall_ms is not None
        and len(layer_summaries) >= 2
        and win_a is not None
        and win_a["presents_during_stall"] >= 20
        and max_gap_metal is not None
        and max_gap_metal < threshold_ms
    )
    view_independent = bool(
        stall_ms is not None
        and len(layer_summaries) >= 2
        and views["window_a_views_during_stall"] >= 30
        and max_gap_view is not None
        and max_gap_view < threshold_ms
        and views["window_b_views_during_stall"] == 0
        and views["window_b_saw_initial"]
        and views["window_b_saw_resumed"]
    )

    return {
        "backend": backend,
        "binary": str(binary),
        "sha256": bench.sha256_file(binary),
        "screen_locked": screen_locked,
        "stall_measured_ms": stall_ms,
        "distinct_metal_layers": len(layer_summaries),
        "view_pipeline": views,
        "window_a_metal": win_a,
        "window_b_metal": win_b,
        "layers": {str(k): v for k, v in layer_summaries.items()},
        "view_independent": view_independent,
        "metal_independent": metal_independent,
        "independent": metal_independent if not screen_locked else view_independent,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gpui", help="GPUI release binary")
    parser.add_argument("--rune", help="Rune release binary")
    parser.add_argument("--stall-seconds", type=float, default=1.6, help="Window B stall duration")
    parser.add_argument("--out", help="Output directory")
    args = parser.parse_args()

    if not args.gpui and not args.rune:
        parser.error("provide at least one of --gpui or --rune")

    out_dir = Path(args.out).resolve() if args.out else Path(tempfile.mkdtemp(prefix="mf-two-win-stall-"))
    out_dir.mkdir(parents=True, exist_ok=True)
    dylib = bench.build_probe_dylib(out_dir)
    locked = is_screen_locked()

    awake = subprocess.Popen(["caffeinate", "-d", "-u", "-t", "300"])
    time.sleep(0.5)
    report = {"out": str(out_dir), "stall_seconds": args.stall_seconds, "screen_locked": locked}
    try:
        if args.gpui:
            report["gpui"] = run_backend(
                "gpui", Path(args.gpui).resolve(), dylib, out_dir, args.stall_seconds, locked
            )
        if args.rune:
            report["rune"] = run_backend(
                "rune", Path(args.rune).resolve(), dylib, out_dir, args.stall_seconds, locked
            )
    finally:
        awake.terminate()

    (out_dir / "two_window_stall.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
