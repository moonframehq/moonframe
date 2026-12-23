#!/usr/bin/env python3
"""Correlated cold-start waterfall profiler for GPUI and Rune release builds.

Combines opt-in `MOONFRAME_STARTUP_LOG=1` stage timestamps from Rust with
`present_probe.m` Metal drawable acquisition/commit/presentation events on the
same monotonic clock (CLOCK_UPTIME_RAW / mach_absolute_time) to show where
every millisecond before `nextDrawable` and `presentedTime` goes.
"""

import argparse
import json
import math
import os
import re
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

STARTUP_RE = re.compile(
    r"^moonframe_startup\s+stage=(\S+)\s+ms=([0-9.]+)\s+wall_us=(\d+)\s*$"
)


def parse_wall_calibration(probe_log: Path) -> dict | None:
    if not probe_log.exists():
        return None
    for line in probe_log.read_text().splitlines():
        parts = line.split()
        if len(parts) == 5 and parts[0] == "wall":
            lo_ns, wall_us, hi_ns = int(parts[2]), int(parts[3]), int(parts[4])
            return {"mono_mid_ns": (lo_ns + hi_ns) // 2, "wall_us": wall_us}
    return None


def parse_probe_start_ns(probe_log: Path) -> int | None:
    if not probe_log.exists():
        return None
    for line in probe_log.read_text().splitlines():
        parts = line.split()
        if len(parts) == 5 and parts[0] == "start":
            return int(parts[2])
    return None


def parse_startup_log(app_log: Path) -> list[dict]:
    stages = []
    if not app_log.exists():
        return stages
    for line in app_log.read_text(errors="replace").splitlines():
        m = STARTUP_RE.match(line.strip())
        if m:
            stages.append({
                "stage": m.group(1),
                "rust_ms": float(m.group(2)),
                "wall_us": int(m.group(3)),
            })
    return stages


def is_screen_locked() -> bool | None:
    out = subprocess.run(
        [
            "swift",
            "-e",
            'import CoreGraphics; let d = CGSessionCopyCurrentDictionary() as? [String: Any]; '
            'if let d = d { print(d["CGSSessionScreenIsLocked"] ?? 0) }',
        ],
        capture_output=True,
        text=True,
    ).stdout.strip()
    if out in ("1", "true", "True"):
        return True
    if out in ("0", "false", "False"):
        return False
    return None


def run_trial(
    backend: str,
    binary: Path,
    dylib: Path,
    app_dir: Path,
    trial_dir: Path,
    enable_startup_log: bool = True,
    screen_locked: bool | None = None,
    observe_idle: bool = False,
) -> dict:
    trial_dir.mkdir(parents=True, exist_ok=True)
    user_dir = trial_dir / "user"
    user_dir.mkdir(exist_ok=True)
    probe_log = trial_dir / "present.log"
    app_log = trial_dir / "app.log"

    env = dict(os.environ)
    if observe_idle:
        env = {k: v for k, v in env.items() if not k.startswith("MOONFRAME_")}
        env.update(MOONFRAME_STARTUP_BUTTON="Tick 0", MOONFRAME_LANG="en-US")
    env.update(
        HOME=str(user_dir),
        CFFIXED_USER_HOME=str(user_dir),
        XDG_CONFIG_HOME=str(user_dir / "config"),
        XDG_DATA_HOME=str(user_dir / "data"),
        XDG_CACHE_HOME=str(user_dir / "cache"),
        XDG_STATE_HOME=str(user_dir / "state"),
    )
    env["DYLD_INSERT_LIBRARIES"] = str(dylib)
    env["MF_PRESENT_LOG"] = str(probe_log)
    if enable_startup_log:
        env["MOONFRAME_STARTUP_LOG"] = "1"
    else:
        env.pop("MOONFRAME_STARTUP_LOG", None)

    if backend == "rune":
        cmd = [str(binary), "--no-user", str(app_dir)]
        cwd = app_dir.parent
    else:
        cmd = [str(binary), "--no-user", "--release", str(app_dir)]
        cwd = app_dir.parent

    idle = None
    with open(app_log, "w") as log:
        t0_ns = bench.mach_now_ns()
        proc = subprocess.Popen(cmd, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=cwd)
        try:
            deadline = time.monotonic() + 5.0
            commit_seen_at = None
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    break
                parsed = bench.parse_probe_log(probe_log)
                if any(f.get("presented_media_ns", 0) > 0 for f in parsed["frames"].values()):
                    if observe_idle:
                        # Let the window settle, then take an undisturbed sample.
                        time.sleep(3)
                        start = bench.mach_now_ns()
                        time.sleep(6)
                        end = bench.mach_now_ns()
                        if proc.poll() is not None:
                            raise RuntimeError("window process exited during observation")
                        idle = (start, end)
                    else:
                        time.sleep(0.15)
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
                    proc.wait()

    parsed = bench.parse_probe_log(probe_log)
    cal = parsed["calibrate"]
    wall = parse_wall_calibration(probe_log)
    probe_start_ns = parse_probe_start_ns(probe_log)
    rust_stages = parse_startup_log(app_log)

    timeline = []
    if probe_start_ns is not None:
        timeline.append({
            "stage": "probe_init",
            "since_spawn_ms": round((probe_start_ns - t0_ns) / 1e6, 3),
        })

    if wall and rust_stages:
        # Anchor the first Rust stage to monotonic clock via wall calibration,
        # then add exact Rust monotonic deltas so inter-stage gaps are jitter-free.
        first_wall_us = rust_stages[0]["wall_us"]
        first_mono_ns = wall["mono_mid_ns"] + (first_wall_us - wall["wall_us"]) * 1000
        first_rust_ms = rust_stages[0]["rust_ms"]
        for s in rust_stages:
            delta_ns = round((s["rust_ms"] - first_rust_ms) * 1e6)
            mono_ns = first_mono_ns + delta_ns
            timeline.append({
                "stage": s["stage"],
                "since_spawn_ms": round((mono_ns - t0_ns) / 1e6, 3),
                "rust_ms": s["rust_ms"],
            })

    timeline.extend(metal_stages(parsed, t0_ns))
    timeline.sort(key=lambda item: item["since_spawn_ms"])
    if observe_idle:
        if not idle or not cal or not wall:
            raise ValueError("missing calibrated presentation or idle interval")
        return budget_sample(backend, parsed, timeline, t0_ns, idle)
    return {
        "frames": len(parsed["frames"]),
        "timeline": timeline,
    }


def metal_stages(parsed, origin):
    cal = parsed["calibrate"]
    for stage, key in (("first_acquire", "acquire_ns"), ("first_commit", "commit_after_ns"),
                       ("first_positive_present", "presented_media_ns")):
        offset = 0
        if key == "presented_media_ns":
            if not cal:
                continue
            offset = cal["mono_mid_ns"] - cal["media_ns"]
        stamps = [(f[key], seq) for seq, f in parsed["frames"].items() if f.get(key, 0) > 0]
        if stamps:
            stamp, seq = min(stamps)
            yield {"stage": stage, "since_spawn_ms": (stamp + offset - origin) / 1e6, "seq": seq}


def budget_sample(backend, parsed, timeline, origin, idle):
    """Single-window fixture only. An initial unmapped drawable is common."""
    begin, end = idle
    layers = {b for kind, _, t, _, b in parsed["events"] if kind == "acquire" and t < end}
    if len(layers) != 1 or 0 in layers:
        raise ValueError("ambiguous or missing drawable layer")
    marks = {s["stage"]: s for s in timeline}

    def ms(key):
        return marks[key]["since_spawn_ms"]

    present = marks["first_positive_present"]
    shown = parsed["frames"][present["seq"]]
    if not origin <= shown["acquire_ns"] <= shown["commit_before_ns"] <= shown["commit_after_ns"]:
        raise ValueError("inconsistent drawable lifetime")
    # Metal can finish while the submitting thread is still in commit or
    # descheduled before recording its return. Only entry bounds GPU end.
    commit_start = (shown["commit_before_ns"] - origin) / 1e6
    ready = ms("startup_button_ready")
    cal = parsed["calibrate"]
    offset = cal["mono_mid_ns"] - cal["media_ns"]
    # GPU end of the first frame known to have reached the display. Exclude
    # pre-map drawables and require a successful command buffer (Completed).
    if shown.get("status") != 4 or shown.get("gpu_end_media_ns", 0) <= 0:
        raise ValueError("no successful GPU completion for the first positive drawable")
    usable = (shown["gpu_end_media_ns"] + offset - origin) / 1e6
    if not (ms(f"{backend}_first_view_done") <= ready <= commit_start <= usable
            <= ms("first_positive_present")):
        raise ValueError("cannot link first positive drawable to a ready view")
    idle_seqs = set()
    for kind, seq, stamp, after, media in parsed["events"]:
        if kind in ("acquire", "empty", "commit") and begin <= stamp < end:
            idle_seqs.add(seq)
        if kind == "commit" and begin <= after < end:
            idle_seqs.add(seq)
        if kind == "presented" and media > 0 and begin <= media + offset < end:
            idle_seqs.add(seq)
    return {
        "workspace_loaded_ms": ms("workspace_load_done"),
        "first_view_built_ms": ms(f"{backend}_first_view_done"),
        "control_ready_ms": ready,
        "first_usable_frame_ms": usable,
        "first_gpu_commit_ms": ms("first_commit"),
        "shown_commit_ms": (shown["commit_after_ns"] - origin) / 1e6,
        "first_positive_present_ms": ms("first_positive_present"),
        "idle_start_ms": (begin - origin) / 1e6,
        "idle_duration_ms": (end - begin) / 1e6,
        "idle_frames": len(idle_seqs),
    }


def summarize_trials(trials: list[dict]) -> dict:
    # Preserve canonical stage appearance order from the first complete trial.
    stage_order = []
    seen = set()
    for t in trials:
        for item in t["timeline"]:
            name = item["stage"]
            if name not in seen:
                seen.add(name)
                stage_order.append(name)

    by_stage: dict[str, list[float]] = {name: [] for name in stage_order}
    for t in trials:
        per = {item["stage"]: item["since_spawn_ms"] for item in t["timeline"]}
        for name in stage_order:
            if name in per:
                by_stage[name].append(per[name])

    # Sort stages by their p50 timestamp so the waterfall reads chronologically.
    ordered = sorted(
        stage_order,
        key=lambda name: bench.percentile(by_stage[name], 0.50) or math.inf,
    )

    rows = []
    prev_p50 = 0.0
    for name in ordered:
        st = bench.stats(by_stage[name])
        p50 = st["p50"] if st["p50"] is not None else prev_p50
        rows.append({
            "stage": name,
            "delta_p50_ms": round(p50 - prev_p50, 3),
            **st,
        })
        prev_p50 = p50

    return {"stages": rows, "trials": trials}


def print_waterfall(label: str, summary: dict) -> None:
    print(f"\n=== {label} ===")
    print(f"{'Stage':<28} {'p50 (ms)':>10} {'Δp50 (ms)':>10} {'min':>9} {'p95':>9} {'max':>9} {'n':>4}")
    print("-" * 85)
    for row in summary["stages"]:
        print(
            f"{row['stage']:<28} "
            f"{row['p50']:>10.3f} "
            f"{row['delta_p50_ms']:>+10.3f} "
            f"{row['min']:>9.3f} "
            f"{row['p95']:>9.3f} "
            f"{row['max']:>9.3f} "
            f"{row['n']:>4d}"
        )


def run_interleaved_compare(
    backend: str,
    baseline: Path,
    optimized: Path,
    dylib: Path,
    app_dir: Path,
    out_dir: Path,
    trials: int,
    screen_locked: bool | None,
) -> dict:
    """Run baseline and optimized binaries back-to-back, interleaved per trial,
    with MOONFRAME_STARTUP_LOG unset so production release overhead is zero."""
    base_trials = []
    opt_trials = []
    for i in range(trials):
        b_res = run_trial(
            backend,
            baseline,
            dylib,
            app_dir,
            out_dir / f"cmp-{backend}-base-{i}",
            enable_startup_log=False,
            screen_locked=screen_locked,
        )
        o_res = run_trial(
            backend,
            optimized,
            dylib,
            app_dir,
            out_dir / f"cmp-{backend}-opt-{i}",
            enable_startup_log=False,
            screen_locked=screen_locked,
        )
        base_trials.append(b_res)
        opt_trials.append(o_res)

    def extract(ts: list[dict], stage: str) -> list[float]:
        out = []
        for t in ts:
            for item in t["timeline"]:
                if item["stage"] == stage:
                    out.append(item["since_spawn_ms"])
                    break
        return out

    metrics = {}
    for stage in ("first_acquire", "first_commit", "first_positive_present"):
        b_st = bench.stats(extract(base_trials, stage))
        o_st = bench.stats(extract(opt_trials, stage))
        delta = None
        pct = None
        if b_st["p50"] is not None and o_st["p50"] is not None and b_st["p50"] > 0:
            delta = round(o_st["p50"] - b_st["p50"], 3)
            pct = round(((o_st["p50"] - b_st["p50"]) / b_st["p50"]) * 100.0, 2)
        metrics[stage] = {
            "baseline": b_st,
            "optimized": o_st,
            "delta_p50_ms": delta,
            "delta_p50_pct": pct,
        }

    return {
        "backend": backend,
        "trials": trials,
        "baseline_binary": str(baseline),
        "baseline_sha256": bench.sha256_file(baseline),
        "optimized_binary": str(optimized),
        "optimized_sha256": bench.sha256_file(optimized),
        "metrics": metrics,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gpui", help="GPUI release binary")
    parser.add_argument("--rune", help="Rune release binary")
    parser.add_argument("--baseline-gpui", help="Baseline GPUI release binary for interleaved compare")
    parser.add_argument("--baseline-rune", help="Baseline Rune release binary for interleaved compare")
    parser.add_argument("--trials", type=int, default=5, help="Trials per backend")
    parser.add_argument(
        "--app",
        choices=["minimal", "starter"],
        default="minimal",
        help="Workload: minimal single-mod app or full starter app/",
    )
    parser.add_argument("--out", help="Output directory")
    parser.add_argument("--json", action="store_true", help="Print JSON summary to stdout")
    args = parser.parse_args()

    if not args.gpui and not args.rune:
        parser.error("provide at least one of --gpui or --rune")

    out_dir = Path(args.out).resolve() if args.out else Path(tempfile.mkdtemp(prefix="mf-startup-prof-"))
    out_dir.mkdir(parents=True, exist_ok=True)
    dylib = bench.build_probe_dylib(out_dir)

    if args.app == "minimal":
        app_dir = bench.stage_minimal_app(out_dir)
    else:
        app_dir = REPO / "app"

    locked = is_screen_locked()
    report = {
        "out": str(out_dir),
        "app": args.app,
        "trials": args.trials,
        "screen_locked": locked,
        "load_avg_start": [round(x, 2) for x in os.getloadavg()],
    }
    for backend, bin_arg, base_arg in [
        ("gpui", args.gpui, args.baseline_gpui),
        ("rune", args.rune, args.baseline_rune),
    ]:
        if not bin_arg:
            continue
        binary = Path(bin_arg).resolve()
        trial_results = []
        for i in range(args.trials):
            res = run_trial(
                backend, binary, dylib, app_dir, out_dir / f"{backend}-{i}", screen_locked=locked
            )
            trial_results.append(res)
        summary = summarize_trials(trial_results)
        summary["binary"] = str(binary)
        summary["sha256"] = bench.sha256_file(binary)
        report[backend] = summary
        if not args.json:
            print_waterfall(f"{backend.upper()} ({args.app}, n={args.trials})", summary)
        if base_arg:
            cmp_res = run_interleaved_compare(
                backend,
                Path(base_arg).resolve(),
                binary,
                dylib,
                app_dir,
                out_dir,
                args.trials,
                locked,
            )
            report[f"{backend}_compare"] = cmp_res
            if not args.json:
                print(f"\n=== {backend.upper()} INTERLEAVED COMPARE ({args.app}, n={args.trials}, STARTUP_LOG unset) ===")
                for stage, m in cmp_res["metrics"].items():
                    b50 = m["baseline"]["p50"]
                    o50 = m["optimized"]["p50"]
                    if b50 is not None and o50 is not None:
                        print(
                            f"  {stage:<24} base p50={b50:>8.3f} ms  opt p50={o50:>8.3f} ms  "
                            f"delta={m['delta_p50_ms']:>+8.3f} ms ({m['delta_p50_pct']:>+6.2f}%)"
                        )

    report["load_avg_end"] = [round(x, 2) for x in os.getloadavg()]
    (out_dir / "startup_profile.json").write_text(json.dumps(report, indent=2) + "\n")
    if args.json:
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
