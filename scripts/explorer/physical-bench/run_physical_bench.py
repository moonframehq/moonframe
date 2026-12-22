#!/usr/bin/env python3
"""Physical-Mac 120 Hz performance proof for GPUI and Rune release builds.

Measures on real Apple Silicon hardware with live displays awake:
  1. Hardware, OS, display refresh rates, and binary SHA-256 digests.
  2. Cold-start latency (spawn -> first acquire, commit, and positive
     MTLDrawable.presentedTime) across N fresh processes for GPUI and Rune.
  3. Real MTLDrawable.presentedTime latency (commit -> presentedTime, GPU end)
     and idle redraw count (0 frames during steady idle) for GPUI and Rune.
  4. Official tabbench (--foreground) and idlebench (--foreground) for GPUI
     built with --features profiler against the 8.33 ms (120 Hz) budget.
"""

import argparse
import hashlib
import json
import math
import os
import platform
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True

REPO = Path(__file__).resolve().parents[3]
HERE = Path(__file__).resolve().parent

MINIMAL_APP = """return mod {
    init = function() return { count = 0 } end,
    update = function(state, msg)
        if msg == "inc" then state.count += 1 end
    end,
    view = function(state)
        return ui.column {
            grow = true,
            gap = "small",
            ui.text { "Physical 120 Hz benchmark" },
            ui.button { "Tick " .. state.count, msg = "inc" },
        }
    end,
}
"""


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def percentile(values: list[float], p: float):
    if not values:
        return None
    s = sorted(values)
    k = (len(s) - 1) * p
    lo = math.floor(k)
    hi = math.ceil(k)
    if lo == hi:
        return round(s[lo], 3)
    return round(s[lo] + (s[hi] - s[lo]) * (k - lo), 3)


def stats(values: list[float]) -> dict:
    if not values:
        return {"n": 0, "min": None, "p50": None, "p95": None, "p99": None, "max": None}
    return {
        "n": len(values),
        "min": round(min(values), 3),
        "p50": percentile(values, 0.50),
        "p95": percentile(values, 0.95),
        "p99": percentile(values, 0.99),
        "max": round(max(values), 3),
    }


def collect_hardware() -> dict:
    def cmd(args):
        return subprocess.run(args, capture_output=True, text=True).stdout.strip()

    sw_vers = cmd(["sw_vers"])
    hw_model = cmd(["sysctl", "-n", "hw.model"])
    cpu_brand = cmd(["sysctl", "-n", "machdep.cpu.brand_string"])
    ncpu = cmd(["sysctl", "-n", "hw.ncpu"])
    perf_cores = cmd(["sysctl", "-n", "hw.perflevel0.physicalcpu"])
    eff_cores = cmd(["sysctl", "-n", "hw.perflevel1.physicalcpu"])
    mem_bytes = int(cmd(["sysctl", "-n", "hw.memsize"]) or "0")

    display_swift = (
        'import CoreGraphics; var c: UInt32 = 0; CGGetOnlineDisplayList(0, nil, &c); '
        'var ids = [CGDirectDisplayID](repeating: 0, count: Int(c)); '
        'CGGetOnlineDisplayList(c, &ids, &c); '
        'for id in ids { let m = CGDisplayCopyDisplayMode(id); '
        'print("\\(id),\\(CGDisplayIsBuiltin(id)),\\(CGDisplayIsAsleep(id)),'
        '\\(CGDisplayIsActive(id)),\\(m?.pixelWidth ?? 0)x\\(m?.pixelHeight ?? 0),'
        '\\(m?.refreshRate ?? 0)") }'
    )
    displays = []
    for line in cmd(["swift", "-e", display_swift]).splitlines():
        parts = line.split(",")
        if len(parts) == 6:
            displays.append({
                "id": int(parts[0]),
                "builtin": parts[1] == "1",
                "asleep": parts[2] == "1",
                "active": parts[3] == "1",
                "pixels": parts[4],
                "refresh_hz": round(float(parts[5]), 3),
            })

    locked_raw = cmd([
        "swift",
        "-e",
        'import CoreGraphics; let d = CGSessionCopyCurrentDictionary() as? [String: Any]; '
        'print(d?["CGSSessionScreenIsLocked"] ?? 0)',
    ])
    screen_locked = locked_raw in ("1", "true", "True")
    load_avg = os.getloadavg()

    return {
        "model": hw_model,
        "cpu": cpu_brand,
        "cores_total": int(ncpu) if ncpu.isdigit() else None,
        "cores_perf": int(perf_cores) if perf_cores.isdigit() else None,
        "cores_eff": int(eff_cores) if eff_cores.isdigit() else None,
        "memory_gb": round(mem_bytes / (1024**3), 1),
        "os": sw_vers.replace("\n", " | "),
        "arch": platform.machine(),
        "screen_locked": screen_locked,
        "load_avg": [round(x, 2) for x in load_avg],
        "displays": displays,
    }


def build_probe_dylib(out_dir: Path) -> Path:
    dylib = out_dir / "libpresent_probe.dylib"
    subprocess.run(
        [
            "clang",
            "-O2",
            "-dynamiclib",
            "-fobjc-arc",
            "-framework",
            "Foundation",
            "-framework",
            "Metal",
            "-framework",
            "QuartzCore",
            str(HERE / "present_probe.m"),
            "-o",
            str(dylib),
        ],
        check=True,
    )
    return dylib


def parse_probe_log(path: Path) -> dict:
    events = []
    if not path.exists():
        return {"events": events, "calibrate": None, "frames": {}}
    cal = None
    frames = {}
    for line in path.read_text().splitlines():
        parts = line.split()
        if len(parts) != 5:
            continue
        kind, seq_s, t_s, a_s, b_s = parts
        seq, t_ns, a, b = int(seq_s), int(t_s), int(a_s), int(b_s)
        events.append((kind, seq, t_ns, a, b))
        if kind == "calibrate" and cal is None:
            cal = {"mono_mid_ns": (t_ns + b) // 2, "media_ns": a}
        elif seq > 0:
            f = frames.setdefault(seq, {})
            if kind == "acquire":
                f["acquire_ns"] = t_ns
                f["drawable_id"] = a
            elif kind == "commit":
                f["commit_before_ns"] = t_ns
                f["commit_after_ns"] = a
            elif kind == "complete":
                f["complete_ns"] = t_ns
                f["status"] = a
                f["gpu_end_media_ns"] = b
            elif kind == "presented":
                f["presented_cb_ns"] = t_ns
                f["presented_media_ns"] = b
    return {"events": events, "calibrate": cal, "frames": frames}


def mach_now_ns() -> int:
    # Use time.CLOCK_UPTIME_RAW (matches mach_absolute_time on macOS!).
    return time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)


def stage_minimal_app(root: Path) -> Path:
    app_dir = root / "app"
    app_dir.mkdir(parents=True, exist_ok=True)
    (app_dir / "main.luau").write_text(MINIMAL_APP)
    shutil.copy2(REPO / "app" / "style.luau", app_dir / "style.luau")
    return app_dir


def run_cold_start_and_idle(
    name: str,
    binary: Path,
    dylib: Path,
    app_dir: Path,
    out_dir: Path,
    trials: int,
    idle_seconds: float,
    screen_locked: bool = False,
) -> dict:
    cold_acquire_ms = []
    cold_commit_ms = []
    cold_present_ms = []
    commit_to_present_ms = []
    positive_presents = 0
    zero_presents = 0
    raw_trials = []

    for i in range(trials):
        trial_dir = out_dir / f"cold-{name}-{i}"
        trial_dir.mkdir(parents=True, exist_ok=True)
        user_dir = trial_dir / "user"
        user_dir.mkdir()
        probe_log = trial_dir / "present.log"
        env = dict(os.environ)
        env["DYLD_INSERT_LIBRARIES"] = str(dylib)
        env["MF_PRESENT_LOG"] = str(probe_log)

        if name == "rune":
            cmd = [str(binary), "--no-user"]
        else:
            cmd = [str(binary), "--user", str(user_dir), "--no-user", "--release", str(app_dir)]
        t0_ns = mach_now_ns()
        with open(trial_dir / "app.log", "w") as log:
            proc = subprocess.Popen(cmd, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=app_dir.parent)
            try:
                # Wait until first presented event arrives (or 4s timeout).
                # When the screen is locked, WindowServer suppresses scanout
                # (`presentedTime == 0.0`), so stop shortly after frame 1 commits.
                deadline = time.monotonic() + 4.0
                parsed = None
                commit_seen_at = None
                while time.monotonic() < deadline:
                    if proc.poll() is not None:
                        break
                    parsed = parse_probe_log(probe_log)
                    if any(f.get("presented_media_ns", 0) > 0 for f in parsed["frames"].values()):
                        time.sleep(0.15)
                        parsed = parse_probe_log(probe_log)
                        break
                    if screen_locked and 1 in parsed["frames"] and "commit_after_ns" in parsed["frames"][1]:
                        if commit_seen_at is None:
                            commit_seen_at = time.monotonic()
                        elif time.monotonic() - commit_seen_at >= 0.25:
                            break
                    time.sleep(0.02)
            finally:
                if proc.poll() is None:
                    proc.send_signal(signal.SIGTERM)
                    try:
                        proc.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        proc.kill()

        parsed = parse_probe_log(probe_log)
        cal = parsed["calibrate"]
        # Media-to-monotonic offset: mono_ns = media_ns + offset
        offset_ns = (cal["mono_mid_ns"] - cal["media_ns"]) if cal else 0
        f1 = parsed["frames"].get(1, {})
        acq_ms = (f1["acquire_ns"] - t0_ns) / 1e6 if "acquire_ns" in f1 else None
        com_ms = (f1["commit_after_ns"] - t0_ns) / 1e6 if "commit_after_ns" in f1 else None
        # First drawable with a real positive MTLDrawable.presentedTime > 0
        # (frame 1 may commit pre-map with presentedTime == 0.0 on macOS).
        first_pos_seq = next(
            (seq for seq in sorted(parsed["frames"]) if parsed["frames"][seq].get("presented_media_ns", 0) > 0),
            None,
        )
        pres_ms = None
        first_pos_s = 0.0
        if first_pos_seq is not None and cal:
            first_pos_media = parsed["frames"][first_pos_seq]["presented_media_ns"]
            first_pos_s = first_pos_media / 1e9
            pres_mono = first_pos_media + offset_ns
            pres_ms = (pres_mono - t0_ns) / 1e6
        if acq_ms is not None:
            cold_acquire_ms.append(acq_ms)
        if com_ms is not None:
            cold_commit_ms.append(com_ms)
        if pres_ms is not None:
            cold_present_ms.append(pres_ms)

        for seq, f in sorted(parsed["frames"].items()):
            if "presented_media_ns" in f:
                if f["presented_media_ns"] > 0:
                    positive_presents += 1
                    if "commit_before_ns" in f and cal:
                        pres_mono = f["presented_media_ns"] + offset_ns
                        c2p = (pres_mono - f["commit_before_ns"]) / 1e6
                        if 0.0 <= c2p < 200.0:
                            commit_to_present_ms.append(c2p)
                else:
                    zero_presents += 1

        raw_trials.append({
            "trial": i,
            "frames": len(parsed["frames"]),
            "first_acquire_ms": round(acq_ms, 3) if acq_ms is not None else None,
            "first_commit_ms": round(com_ms, 3) if com_ms is not None else None,
            "first_positive_seq": first_pos_seq,
            "first_present_ms": round(pres_ms, 3) if pres_ms is not None else None,
            "first_presented_time_s": round(first_pos_s, 6),
        })

    # Idle redraw measurement: launch, let settle 3.0s, then count drawables for idle_seconds.
    idle_dir = out_dir / f"idle-{name}"
    idle_dir.mkdir(parents=True, exist_ok=True)
    user_dir = idle_dir / "user"
    user_dir.mkdir()
    probe_log = idle_dir / "present.log"
    env = dict(os.environ)
    env["DYLD_INSERT_LIBRARIES"] = str(dylib)
    env["MF_PRESENT_LOG"] = str(probe_log)
    if name == "rune":
        cmd = [str(binary), "--no-user"]
    else:
        cmd = [str(binary), "--user", str(user_dir), "--no-user", "--release", str(app_dir)]
    with open(idle_dir / "app.log", "w") as log:
        proc = subprocess.Popen(cmd, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=app_dir.parent)
        try:
            time.sleep(3.0)
            idle_start_ns = mach_now_ns()
            time.sleep(idle_seconds)
            idle_end_ns = mach_now_ns()
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()

    idle_parsed = parse_probe_log(probe_log)
    idle_acquires = sum(
        1
        for f in idle_parsed["frames"].values()
        if "acquire_ns" in f and idle_start_ns <= f["acquire_ns"] <= idle_end_ns
    )
    idle_presents = sum(
        1
        for f in idle_parsed["frames"].values()
        if "presented_cb_ns" in f and idle_start_ns <= f["presented_cb_ns"] <= idle_end_ns
    )
    idle_positive = sum(
        1 for f in idle_parsed["frames"].values() if f.get("presented_media_ns", 0) > 0
    )

    return {
        "backend": name,
        "binary": str(binary),
        "sha256": sha256_file(binary),
        "cold_start": {
            "trials": trials,
            "first_acquire_ms": stats(cold_acquire_ms),
            "first_commit_ms": stats(cold_commit_ms),
            "first_present_ms": stats(cold_present_ms),
            "raw": raw_trials,
        },
        "metal_presentation": {
            "positive_presented_time_count": positive_presents,
            "zero_presented_time_count": zero_presents,
            "commit_to_present_ms": stats(commit_to_present_ms),
        },
        "idle": {
            "settle_s": 3.0,
            "measured_s": idle_seconds,
            "total_frames_from_launch": len(idle_parsed["frames"]),
            "total_positive_presents": idle_positive,
            "idle_acquires": idle_acquires,
            "idle_presents": idle_presents,
        },
    }


def run_active_cadence(
    name: str,
    binary: Path,
    dylib: Path,
    out_dir: Path,
    seconds: float = 2.0,
) -> dict:
    """Measure real MTLDrawable.presentedTime cadence on an actively animating view."""
    run_dir = out_dir / f"cadence-{name}"
    app_dir = run_dir / "app"
    app_dir.mkdir(parents=True, exist_ok=True)
    (app_dir / "main.luau").write_text(
        'return mod { view = function() return ui.column { grow = true, ui.icon { "loader", spin = true }, ui.text { "120Hz cadence" } } end }\n'
    )
    shutil.copy2(REPO / "app" / "style.luau", app_dir / "style.luau")
    user_dir = run_dir / "user"
    user_dir.mkdir(exist_ok=True)
    probe_log = run_dir / "present.log"
    env = dict(os.environ)
    env["DYLD_INSERT_LIBRARIES"] = str(dylib)
    env["MF_PRESENT_LOG"] = str(probe_log)
    if name == "rune":
        cmd = [str(binary), "--no-user"]
    else:
        cmd = [str(binary), "--user", str(user_dir), "--no-user", "--release", str(app_dir)]
    with open(run_dir / "app.log", "w") as log:
        proc = subprocess.Popen(cmd, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=run_dir)
        try:
            time.sleep(seconds)
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()

    parsed = parse_probe_log(probe_log)
    cal = parsed["calibrate"]
    offset_ns = (cal["mono_mid_ns"] - cal["media_ns"]) if cal else 0
    pos_times = []
    c2p_ms = []
    zero_count = 0
    for seq in sorted(parsed["frames"]):
        f = parsed["frames"][seq]
        if "presented_media_ns" not in f:
            continue
        pm = f["presented_media_ns"]
        if pm > 0:
            pos_times.append(pm)
            if "commit_before_ns" in f and cal:
                c2p = ((pm + offset_ns) - f["commit_before_ns"]) / 1e6
                if 0.0 <= c2p < 200.0:
                    c2p_ms.append(c2p)
        else:
            zero_count += 1
    deltas_ms = [
        (pos_times[i] - pos_times[i - 1]) / 1e6
        for i in range(1, len(pos_times))
        if pos_times[i] > pos_times[i - 1]
    ]
    return {
        "duration_s": seconds,
        "positive_presents": len(pos_times),
        "zero_presents": zero_count,
        "commit_to_present_ms": stats(c2p_ms),
        "inter_present_ms": stats(deltas_ms),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gpui", required=True, help="GPUI release moonframe binary")
    parser.add_argument("--gpui-profiler", help="GPUI release profiler moonframe binary for tabbench/idlebench")
    parser.add_argument("--rune", required=True, help="Rune release moonframe binary")
    parser.add_argument("--trials", type=int, default=7, help="Cold-start trials per backend")
    parser.add_argument("--idle-seconds", type=float, default=6.0, help="Idle measurement window")
    parser.add_argument("--out", help="Output directory")
    args = parser.parse_args()

    out_dir = Path(args.out).resolve() if args.out else Path(tempfile.mkdtemp(prefix="mf-phys-bench-"))
    out_dir.mkdir(parents=True, exist_ok=True)
    dylib = build_probe_dylib(out_dir)
    app_dir = stage_minimal_app(out_dir)

    awake = subprocess.Popen(["caffeinate", "-d", "-u", "-t", "300"])
    time.sleep(0.8)
    try:
        hw = collect_hardware()
        locked = bool(hw.get("screen_locked"))
        gpui_res = run_cold_start_and_idle(
            "gpui", Path(args.gpui), dylib, app_dir, out_dir, args.trials, args.idle_seconds, locked
        )
        gpui_res["active_cadence"] = run_active_cadence("gpui", Path(args.gpui), dylib, out_dir, 2.0)
        rune_res = run_cold_start_and_idle(
            "rune", Path(args.rune), dylib, app_dir, out_dir, args.trials, args.idle_seconds, locked
        )
        rune_res["active_cadence"] = run_active_cadence("rune", Path(args.rune), dylib, out_dir, 2.0)

        tabbench_summary = None
        idlebench_summary = None
        if args.gpui_profiler:
            tb_out = out_dir / "tabbench"
            subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(REPO / "scripts" / "tabbench.py"),
                    "--binary",
                    str(args.gpui_profiler),
                    "--foreground",
                    "--seconds",
                    "8",
                    "--idle-seconds",
                    "4",
                    "--out",
                    str(tb_out),
                ],
                check=True,
                cwd=REPO,
            )
            tabbench_summary = json.loads((tb_out / "summary.json").read_text())

            ib_out = out_dir / "idlebench"
            subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(REPO / "scripts" / "idlebench.py"),
                    "--binary",
                    str(args.gpui_profiler),
                    "--foreground",
                    "--settle",
                    "4",
                    "--seconds",
                    "6",
                    "--out",
                    str(ib_out),
                    "app",
                ],
                check=True,
                cwd=REPO,
            )
            idlebench_summary = json.loads((ib_out / "idle.json").read_text())
    finally:
        awake.terminate()

    report = {
        "out": str(out_dir),
        "hardware": hw,
        "gpui": gpui_res,
        "rune": rune_res,
        "gpui_profiler_sha256": sha256_file(Path(args.gpui_profiler)) if args.gpui_profiler else None,
        "tabbench": tabbench_summary,
        "idlebench": idlebench_summary,
    }
    (out_dir / "physical_bench.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
