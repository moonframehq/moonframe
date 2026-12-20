#!/usr/bin/env python3
"""Local continuous soak harness for Moonmail using `moonmail-test-maild`.

Clean-room MIT harness. Starts an ephemeral `moonmail-test-maild --seed-corpus`
daemon, drives continuous SMTP deliveries, IMAP TLS syncs, message reads, FTS5
searches, folder switches, and rest plateaus via `moonmail-bench soak-driver`,
continuously samples OS RSS/footprint, and checks flat-line memory growth
(< 5%/hr by default) with a built-in `--break-check` leak verification mode.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Any


def moonmail_root() -> Path:
    return Path(__file__).resolve().parent.parent


def sample_pid_mb(pid: int) -> float | None:
    """Sample resident memory (MiB) for `pid` on Linux (PSS/RSS) or macOS/Unix (RSS)."""
    if sys.platform.startswith("linux"):
        for path, keys in (
            (f"/proc/{pid}/smaps_rollup", ("Pss:", "Rss:")),
            (f"/proc/{pid}/status", ("VmRSS:",)),
        ):
            try:
                text = Path(path).read_text(encoding="utf-8")
            except OSError:
                continue
            for key in keys:
                for line in text.splitlines():
                    if line.startswith(key):
                        parts = line.split()
                        if len(parts) >= 2:
                            try:
                                return round(float(parts[1]) / 1024.0, 3)
                            except ValueError:
                                pass
    try:
        out = subprocess.check_output(
            ["ps", "-o", "rss=", "-p", str(pid)],
            stderr=subprocess.DEVNULL,
            text=True,
        ).strip()
        if out:
            return round(float(out) / 1024.0, 3)
    except (OSError, subprocess.SubprocessError, ValueError):
        return None
    return None


def build_binaries(release: bool) -> tuple[Path, Path]:
    root = moonmail_root()
    cmd = [
        "cargo",
        "build",
        "--locked",
        "-p",
        "moonmail-test-maild",
        "-p",
        "moonmail-bench",
    ]
    if release:
        cmd.append("--release")
    proc = subprocess.run(cmd, cwd=root, check=False)
    if proc.returncode != 0:
        raise RuntimeError(f"cargo build failed with exit code {proc.returncode}")
    profile = "release" if release else "debug"
    target_root = Path(os.environ["CARGO_TARGET_DIR"]) if os.environ.get("CARGO_TARGET_DIR") else (root.parent.parent / "target")
    target = target_root / profile
    ext = ".exe" if os.name == "nt" else ""
    return target / f"moonmail-test-maild{ext}", target / f"moonmail-bench{ext}"


def wait_for_ready(state_dir: Path, timeout_s: float = 30.0) -> dict[str, Any]:
    ready = state_dir / "ready.json"
    ca = state_dir / "ca.der"
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if ready.is_file() and ca.is_file():
            return json.loads(ready.read_text(encoding="utf-8"))
        time.sleep(0.05)
    raise TimeoutError(f"moonmail-test-maild did not become ready in {state_dir}")


def compute_rest_levels(
    samples: list[dict[str, Any]],
    rest_windows: list[dict[str, Any]],
    duration_s: float,
) -> tuple[dict[str, Any] | None, dict[str, Any] | None]:
    """Select the early (first-half) and final rest-phase median RSS levels."""
    levels: list[dict[str, Any]] = []
    for win in rest_windows:
        start_s = float(win["start_s"])
        end_s = float(win["end_s"])
        vals = [
            float(s["rss_mb"])
            for s in samples
            if start_s <= float(s["elapsed_s"]) <= end_s and s.get("rss_mb") is not None
        ]
        if not vals and win.get("end_rss_mb") is not None:
            vals = [float(win["end_rss_mb"])]
        if vals:
            levels.append(
                {
                    "cycle": int(win["cycle"]),
                    "start_s": start_s,
                    "end_s": end_s,
                    "mid_s": round((start_s + end_s) / 2.0, 3),
                    "median_mb": round(statistics.median(vals), 3),
                    "samples": len(vals),
                }
            )
    if len(levels) < 2:
        return (levels[0], None) if levels else (None, None)

    halfway = duration_s / 2.0
    first_half = [lvl for lvl in levels[:-1] if lvl["end_s"] <= halfway]
    early = first_half[-1] if first_half else levels[0]
    late = levels[-1]
    return early, late


def evaluate_soak(
    data: dict[str, Any],
    *,
    max_start_mb: float = 256.0,
    max_peak_mb: float = 384.0,
    max_rest_mb: float = 320.0,
    max_growth_pct_per_hr: float = 5.0,
    flat_floor_mb: float | None = None,
) -> tuple[dict[str, Any], list[str]]:
    """Compute summary metrics and check memory ceilings + flat-line growth."""
    samples = data.get("samples", [])
    rest_windows = data.get("rest_windows", [])
    duration_s = float(data.get("duration_s", 0.0))

    rss_values = [float(s["rss_mb"]) for s in samples if s.get("rss_mb") is not None]
    start_mb = float(data.get("start_mb") or (rss_values[0] if rss_values else 0.0))
    peak_mb = max(rss_values) if rss_values else start_mb

    early, late = compute_rest_levels(samples, rest_windows, duration_s)
    rest_mb = late["median_mb"] if late else (rss_values[-1] if rss_values else start_mb)

    growth_pct_per_hr: float | None = None
    delta_mb: float | None = None
    span_s: float | None = None
    if early and late and late["mid_s"] > early["mid_s"] and early["median_mb"] > 0:
        span_s = round(late["mid_s"] - early["mid_s"], 3)
        delta_mb = round(late["median_mb"] - early["median_mb"], 3)
        hours = span_s / 3600.0
        growth_pct_per_hr = round(((delta_mb / early["median_mb"]) * 100.0) / hours, 2)

    # Short smoke runs (<10 min) scale tiny OS page rounding heavily when
    # annualized to 1 hour, so allow a small configurable absolute floor there.
    effective_floor = (
        flat_floor_mb if flat_floor_mb is not None else (0.0 if duration_s >= 600.0 else 0.5)
    )

    failures: list[str] = []
    if data.get("driver_exit_code", 0) != 0:
        failures.append(f"FAIL driver_exit_code: {data.get('driver_exit_code')}")
    if start_mb > max_start_mb:
        failures.append(f"FAIL start_mb: {start_mb:.1f} MB > limit {max_start_mb:.1f} MB")
    if peak_mb > max_peak_mb:
        failures.append(f"FAIL peak_mb: {peak_mb:.1f} MB > limit {max_peak_mb:.1f} MB")
    if rest_mb > max_rest_mb:
        failures.append(f"FAIL rest_mb: {rest_mb:.1f} MB > limit {max_rest_mb:.1f} MB")
    if growth_pct_per_hr is None:
        failures.append(
            "FAIL insufficient_samples: fewer than two completed rest phases to measure growth"
        )
    elif (
        growth_pct_per_hr > max_growth_pct_per_hr
        and delta_mb is not None
        and delta_mb > effective_floor
    ):
        failures.append(
            f"FAIL flat_line: {growth_pct_per_hr:+.2f}%/hr > {max_growth_pct_per_hr:.1f}%/hr "
            f"(early={early['median_mb']:.1f} MB -> late={late['median_mb']:.1f} MB, "
            f"delta={delta_mb:+.2f} MB over {span_s:.1f}s)"
        )

    summary = {
        "start_mb": round(start_mb, 3),
        "peak_mb": round(peak_mb, 3),
        "rest_mb": round(rest_mb, 3),
        "early_rest": early,
        "late_rest": late,
        "delta_mb": delta_mb,
        "span_s": span_s,
        "growth_pct_per_hr": growth_pct_per_hr,
        "effective_floor_mb": effective_floor,
        "passed": len(failures) == 0,
    }
    return summary, failures


def format_markdown(
    data: dict[str, Any],
    summary: dict[str, Any],
    failures: list[str],
) -> str:
    lines = [
        f"# Moonmail Soak Report: {data.get('label', 'soak')}",
        "",
        f"- Platform: `{data.get('os')}/{data.get('arch')}`",
        f"- Duration: `{data.get('duration_s')}s` (seed corpus: `{data.get('seed_corpus')}` messages)",
        f"- Leak injection (`--leak-kb-per-read`): `{data.get('leak_kb_per_read', 0)} KiB`",
        "",
        "## Memory & Flat-Line Summary",
        "",
        "| Metric | Value |",
        "| --- | ---: |",
        f"| Start RSS | {summary['start_mb']:.2f} MiB |",
        f"| Peak RSS | {summary['peak_mb']:.2f} MiB |",
        f"| Rest RSS | {summary['rest_mb']:.2f} MiB |",
    ]
    if summary.get("early_rest") and summary.get("late_rest"):
        e = summary["early_rest"]
        l = summary["late_rest"]
        lines.append(
            f"| Early rest (cycle {e['cycle']}, t={e['mid_s']:.1f}s) | {e['median_mb']:.2f} MiB |"
        )
        lines.append(
            f"| Late rest (cycle {l['cycle']}, t={l['mid_s']:.1f}s) | {l['median_mb']:.2f} MiB |"
        )
    if summary.get("growth_pct_per_hr") is not None:
        lines.append(
            f"| Flat-line growth | {summary['growth_pct_per_hr']:+.2f}%/hr "
            f"({summary['delta_mb']:+.2f} MiB over {summary['span_s']:.1f}s) |"
        )

    totals = data.get("totals", {})
    if totals:
        lines.extend(
            [
                "",
                "## Workload Totals",
                "",
                f"- Cycles: `{totals.get('cycles', 0)}`",
                f"- Messages in archive: `{totals.get('total_messages', 0)}`",
                f"- Delivered over SMTP TLS: `{totals.get('delivered', 0)}`",
                f"- Reads: `{totals.get('reads', 0)}`",
                f"- Searches: `{totals.get('searches', 0)}`",
                f"- Folder switches: `{totals.get('switches', 0)}`",
            ]
        )

    lines.append("")
    if failures:
        lines.extend(failures)
    else:
        lines.append("PASS: memory ceilings and flat-line growth check (< 5.0%/hr) passed.")
    return "\n".join(lines) + "\n"


def run_soak_once(
    *,
    label: str,
    duration_s: int,
    cycle_s: int,
    seed_corpus: int,
    deliver_per_cycle: int,
    reads_per_cycle: int,
    sample_secs: float,
    leak_kb_per_read: int,
    maild_bin: Path,
    bench_bin: Path,
) -> dict[str, Any]:
    with tempfile.TemporaryDirectory(prefix="moonmail-soak-") as tmp:
        tmp_path = Path(tmp)
        maild_state = tmp_path / "maild"
        data_dir = tmp_path / "archive"
        maild_state.mkdir()
        data_dir.mkdir()

        max_messages = max(1024, seed_corpus + (duration_s // max(1, cycle_s) + 10) * max(1, deliver_per_cycle) * 4)
        max_bytes = max(128 * 1024 * 1024, seed_corpus * 32 * 1024)

        maild_proc = subprocess.Popen(
            [
                str(maild_bin),
                "--ephemeral-ports",
                "--no-idle",
                "--io-timeout",
                "120",
                "--seed-corpus",
                str(seed_corpus),
                "--max-messages",
                str(max_messages),
                "--max-bytes",
                str(max_bytes),
                "--state",
                str(maild_state),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            wait_for_ready(maild_state, timeout_s=30.0)
            driver_proc = subprocess.Popen(
                [
                    str(bench_bin),
                    "soak-driver",
                    "--maild-state",
                    str(maild_state),
                    "--data-dir",
                    str(data_dir),
                    "--duration-secs",
                    str(duration_s),
                    "--cycle-secs",
                    str(cycle_s),
                    "--deliver-per-cycle",
                    str(deliver_per_cycle),
                    "--reads-per-cycle",
                    str(reads_per_cycle),
                    "--leak-kb-per-read",
                    str(leak_kb_per_read),
                ],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                bufsize=1,
            )

            samples: list[dict[str, Any]] = []
            events: list[dict[str, Any]] = []
            rest_windows: list[dict[str, Any]] = []
            open_rest: dict[str, Any] | None = None
            start_mb: float | None = None
            totals: dict[str, Any] = {}
            stop_sampling = threading.Event()
            lock = threading.Lock()
            t0 = time.monotonic()

            def sampler() -> None:
                while not stop_sampling.is_set():
                    rss = sample_pid_mb(driver_proc.pid)
                    if rss is not None:
                        with lock:
                            samples.append(
                                {
                                    "elapsed_s": round(time.monotonic() - t0, 3),
                                    "rss_mb": rss,
                                    "source": "os",
                                }
                            )
                    stop_sampling.wait(sample_secs)

            sampler_thread = threading.Thread(target=sampler, daemon=True)
            sampler_thread.start()

            assert driver_proc.stdout is not None
            for raw_line in driver_proc.stdout:
                line = raw_line.strip()
                if not line:
                    continue
                try:
                    ev = json.loads(line)
                except json.JSONDecodeError:
                    continue
                events.append(ev)
                kind = ev.get("event")
                if ev.get("rss_mb") is not None:
                    with lock:
                        samples.append(
                            {
                                "elapsed_s": float(ev.get("elapsed_s", round(time.monotonic() - t0, 3))),
                                "rss_mb": float(ev["rss_mb"]),
                                "source": f"driver:{kind}",
                            }
                        )
                if kind == "ready" and start_mb is None:
                    start_mb = sample_pid_mb(driver_proc.pid) or ev.get("rss_mb")
                elif kind == "phase" and ev.get("phase") == "rest":
                    open_rest = {
                        "cycle": int(ev.get("cycle", 0)),
                        "start_s": float(ev.get("elapsed_s", time.monotonic() - t0)),
                    }
                elif kind == "phase_end" and ev.get("phase") == "rest" and open_rest is not None:
                    open_rest["end_s"] = float(ev.get("elapsed_s", time.monotonic() - t0))
                    open_rest["end_rss_mb"] = sample_pid_mb(driver_proc.pid) or ev.get("rss_mb")
                    rest_windows.append(open_rest)
                    open_rest = None
                elif kind == "done":
                    totals = ev

            exit_code = driver_proc.wait()
            stop_sampling.set()
            sampler_thread.join(timeout=2.0)
            driver_stderr = driver_proc.stderr.read() if driver_proc.stderr else ""
            if exit_code != 0 and driver_stderr:
                print(driver_stderr, file=sys.stderr)

            samples.sort(key=lambda s: float(s["elapsed_s"]))
            return {
                "schema_version": 1,
                "label": label,
                "os": sys.platform,
                "arch": platform.machine(),
                "duration_s": duration_s,
                "cycle_s": cycle_s,
                "seed_corpus": seed_corpus,
                "deliver_per_cycle": deliver_per_cycle,
                "reads_per_cycle": reads_per_cycle,
                "leak_kb_per_read": leak_kb_per_read,
                "driver_exit_code": exit_code,
                "start_mb": start_mb,
                "totals": totals,
                "rest_windows": rest_windows,
                "samples": samples,
                "events": events,
            }
        finally:
            maild_proc.terminate()
            try:
                maild_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                maild_proc.kill()


def break_check_caught_leak(
    data: dict[str, Any],
    summary: dict[str, Any],
    failures: list[str],
    max_growth_pct_per_hr: float,
) -> bool:
    """Return True only when the workload completed cleanly and measured growth breached the limit."""
    return (
        data.get("driver_exit_code") == 0
        and summary.get("early_rest") is not None
        and summary.get("late_rest") is not None
        and summary.get("growth_pct_per_hr") is not None
        and float(summary["growth_pct_per_hr"]) > max_growth_pct_per_hr
        and any(f.startswith("FAIL flat_line:") for f in failures)
    )


def run_self_test() -> int:
    # Flat run passes.
    flat_data = {
        "label": "flat-test",
        "os": "darwin",
        "arch": "arm64",
        "duration_s": 3600.0,
        "driver_exit_code": 0,
        "start_mb": 40.0,
        "rest_windows": [
            {"cycle": 1, "start_s": 300.0, "end_s": 360.0, "end_rss_mb": 45.0},
            {"cycle": 2, "start_s": 1700.0, "end_s": 1760.0, "end_rss_mb": 45.4},
            {"cycle": 3, "start_s": 3500.0, "end_s": 3560.0, "end_rss_mb": 46.0},
        ],
        "samples": [
            {"elapsed_s": 330.0, "rss_mb": 45.0},
            {"elapsed_s": 1730.0, "rss_mb": 45.4},
            {"elapsed_s": 3530.0, "rss_mb": 46.0},
        ],
    }
    summary, fails = evaluate_soak(flat_data)
    assert not fails, f"expected flat soak to pass, got {fails}"
    assert summary["growth_pct_per_hr"] is not None and summary["growth_pct_per_hr"] < 5.0
    assert not break_check_caught_leak(flat_data, summary, fails, 5.0)

    # Leaking run fails flat-line check and satisfies break-check verification.
    leaky_data = json.loads(json.dumps(flat_data))
    leaky_data["rest_windows"][-1]["end_rss_mb"] = 58.0
    leaky_data["samples"][-1]["rss_mb"] = 58.0
    summary, fails = evaluate_soak(leaky_data)
    assert any(f.startswith("FAIL flat_line:") for f in fails), f"expected flat_line fail, got {fails}"
    assert break_check_caught_leak(leaky_data, summary, fails, 5.0)

    # Insufficient rest phases or crashed driver must NOT falsely pass break-check.
    incomplete = json.loads(json.dumps(flat_data))
    incomplete["rest_windows"] = incomplete["rest_windows"][:1]
    summary, fails = evaluate_soak(incomplete)
    assert any(f.startswith("FAIL insufficient_samples:") for f in fails), f"expected insufficient_samples, got {fails}"
    assert not break_check_caught_leak(incomplete, summary, fails, 5.0)

    crashed = json.loads(json.dumps(leaky_data))
    crashed["driver_exit_code"] = 1
    summary, fails = evaluate_soak(crashed)
    assert not break_check_caught_leak(crashed, summary, fails, 5.0)

    print("soak.py self-test: PASS")
    return 0


def parse_args(argv: list[str]) -> argparse.Namespace:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--label", default="local", help="Label for output JSON/Markdown files")
    ap.add_argument("--minutes", type=float, help="Soak duration in minutes")
    ap.add_argument("--seconds", type=int, default=30, help="Soak duration in seconds (default 30)")
    ap.add_argument("--cycle-secs", type=int, default=10, help="Seconds per soak cycle (default 10)")
    ap.add_argument("--seed-corpus", type=int, default=200, help="Initial messages seeded in maild")
    ap.add_argument("--deliver-per-cycle", type=int, default=2, help="New SMTP messages per cycle")
    ap.add_argument("--reads-per-cycle", type=int, default=25, help="Message opens per cycle")
    ap.add_argument("--sample-secs", type=float, default=1.0, help="OS RSS sample interval in seconds")
    ap.add_argument("--leak-kb-per-read", type=int, default=0, help="Deliberate leak per read (KiB) for break-check")
    ap.add_argument("--max-start-mb", type=float, default=256.0, help="Max start RSS (MiB)")
    ap.add_argument("--max-peak-mb", type=float, default=384.0, help="Max peak RSS (MiB)")
    ap.add_argument("--max-rest-mb", type=float, default=320.0, help="Max final rest RSS (MiB)")
    ap.add_argument("--max-growth-pct", type=float, default=5.0, help="Max flat-line growth %%/hr (default 5.0)")
    ap.add_argument("--flat-floor-mb", type=float, default=None, help="Override absolute MiB noise floor")
    ap.add_argument("--out-dir", type=Path, help="Output directory (default: target/bench)")
    ap.add_argument("--report", type=Path, help="Re-evaluate a saved .soak.json without running")
    ap.add_argument("--break-check", action="store_true", help="Run a controlled leak verification and assert it FAILS flat-line")
    ap.add_argument("--debug", action="store_true", help="Build/run debug binaries instead of --release")
    ap.add_argument("--self-test", action="store_true", help="Run built-in flat-line math tests")
    return ap.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    if args.self_test:
        return run_self_test()

    if args.report:
        data = json.loads(args.report.read_text(encoding="utf-8"))
        summary, failures = evaluate_soak(
            data,
            max_start_mb=args.max_start_mb,
            max_peak_mb=args.max_peak_mb,
            max_rest_mb=args.max_rest_mb,
            max_growth_pct_per_hr=args.max_growth_pct,
            flat_floor_mb=args.flat_floor_mb,
        )
        print(format_markdown(data, summary, failures), end="")
        return 1 if failures else 0

    duration_s = int(round(args.minutes * 60)) if args.minutes is not None else args.seconds
    out_dir = args.out_dir or (moonmail_root() / "target" / "bench")
    out_dir.mkdir(parents=True, exist_ok=True)
    maild_bin, bench_bin = build_binaries(release=not args.debug)

    if args.break_check:
        leak_kb = args.leak_kb_per_read or 256
        data = run_soak_once(
            label=f"{args.label}-break-check",
            duration_s=max(duration_s, 18),
            cycle_s=min(args.cycle_secs, 6),
            seed_corpus=min(args.seed_corpus, 100),
            deliver_per_cycle=max(1, args.deliver_per_cycle),
            reads_per_cycle=max(20, args.reads_per_cycle),
            sample_secs=min(args.sample_secs, 0.5),
            leak_kb_per_read=leak_kb,
            maild_bin=maild_bin,
            bench_bin=bench_bin,
        )
        summary, failures = evaluate_soak(
            data,
            max_start_mb=args.max_start_mb,
            max_peak_mb=args.max_peak_mb,
            max_rest_mb=args.max_rest_mb,
            max_growth_pct_per_hr=args.max_growth_pct,
            flat_floor_mb=args.flat_floor_mb,
        )
        md = format_markdown(data, summary, failures)
        print(md, end="")
        if break_check_caught_leak(data, summary, failures, args.max_growth_pct):
            print("BREAK-CHECK PASSED: soak harness detected deliberate memory leak.")
            return 0
        print(
            "BREAK-CHECK FAILED: deliberate memory leak was NOT measured and caught!",
            file=sys.stderr,
        )
        return 1

    data = run_soak_once(
        label=args.label,
        duration_s=duration_s,
        cycle_s=args.cycle_secs,
        seed_corpus=args.seed_corpus,
        deliver_per_cycle=args.deliver_per_cycle,
        reads_per_cycle=args.reads_per_cycle,
        sample_secs=args.sample_secs,
        leak_kb_per_read=args.leak_kb_per_read,
        maild_bin=maild_bin,
        bench_bin=bench_bin,
    )
    summary, failures = evaluate_soak(
        data,
        max_start_mb=args.max_start_mb,
        max_peak_mb=args.max_peak_mb,
        max_rest_mb=args.max_rest_mb,
        max_growth_pct_per_hr=args.max_growth_pct,
        flat_floor_mb=args.flat_floor_mb,
    )
    data["summary"] = summary
    data["failures"] = failures

    json_path = out_dir / f"{args.label}.soak.json"
    md_path = out_dir / f"{args.label}.soak.md"
    json_path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    md = format_markdown(data, summary, failures)
    md_path.write_text(md, encoding="utf-8")
    print(md, end="")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
