#!/usr/bin/env python3
"""Run, merge, and regression-gate Moonmail latency & memory benchmarks.

Clean-room MIT harness for `moonmail-bench`. Records click-select p50/p95,
list-page p50/p95, search p50/p95, folder-switch p50/p95, and RSS memory
footprint (start/peak/rest) to JSON, and exits non-zero when a run regresses
past configured thresholds against a baseline JSON.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any

LATENCY_METRICS = (
    "click_select_ms",
    "click_select_plain_ms",
    "click_select_html_ms",
    "click_select_large_ms",
    "list_page_ms",
    "search_ms",
    "folder_switch_ms",
)

MEMORY_KEYS = ("start_mb", "peak_mb", "rest_mb")


def moonmail_root() -> Path:
    return Path(__file__).resolve().parent.parent


def load_json(path: Path) -> dict[str, Any]:
    return json.loads(path.read_text(encoding="utf-8"))


def save_json(path: Path, data: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def run_benchmark(
    *,
    label: str,
    messages: int,
    clicks: int,
    pages: int,
    out_path: Path,
    release: bool,
    binary: Path | None,
) -> dict[str, Any]:
    root = moonmail_root()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    if binary is not None:
        cmd = [str(binary)]
    else:
        cmd = ["cargo", "run", "--locked", "-p", "moonmail-bench"]
        if release:
            cmd.append("--release")
        cmd.extend(["--bin", "moonmail-bench", "--"])

    cmd.extend(
        [
            "run",
            "--label",
            label,
            "--messages",
            str(messages),
            "--clicks",
            str(clicks),
            "--pages",
            str(pages),
            "--out",
            str(out_path),
        ]
    )
    proc = subprocess.run(cmd, cwd=root, check=False)
    if proc.returncode != 0:
        raise RuntimeError(f"moonmail-bench run failed with exit code {proc.returncode}")
    return load_json(out_path)


def merge_baselines(reports: list[dict[str, Any]], label: str) -> dict[str, Any]:
    """Merge multiple runs into a conservative worst-of-N baseline JSON."""
    if not reports:
        raise ValueError("at least one report is required for --merge")

    first = reports[0]
    merged_mem: dict[str, float] = {}
    for key in MEMORY_KEYS:
        vals = [float(r.get("memory_mb", {}).get(key, 0.0)) for r in reports]
        merged_mem[key] = round(max(vals), 3)

    merged_metrics: dict[str, dict[str, Any]] = {}
    for metric in LATENCY_METRICS:
        present = [r["metrics"][metric] for r in reports if metric in r.get("metrics", {})]
        if not present:
            continue
        merged_metrics[metric] = {
            "n": min(int(m.get("n", 0)) for m in present),
            "p50_ms": round(max(float(m.get("p50_ms", 0.0)) for m in present), 3),
            "p95_ms": round(max(float(m.get("p95_ms", 0.0)) for m in present), 3),
            "p99_ms": round(max(float(m.get("p99_ms", 0.0)) for m in present), 3),
            "max_ms": round(max(float(m.get("max_ms", 0.0)) for m in present), 3),
            "mean_ms": round(max(float(m.get("mean_ms", 0.0)) for m in present), 3),
        }

    return {
        "schema_version": first.get("schema_version", 1),
        "label": label,
        "timestamp": first.get("timestamp", ""),
        "os": first.get("os", ""),
        "arch": first.get("arch", ""),
        "messages": first.get("messages", 0),
        "merged_runs": len(reports),
        "memory_mb": merged_mem,
        "metrics": merged_metrics,
    }


def compare_reports(
    current: dict[str, Any],
    baseline: dict[str, Any],
    *,
    latency_pct: float = 0.10,
    latency_floor_ms: float = 2.0,
    memory_pct: float = 0.05,
    memory_floor_mb: float = 25.0,
) -> tuple[list[str], list[str]]:
    """Return (failures, notes) comparing `current` against `baseline`.

    Missing required latency metrics, empty sample sets (`n <= 0`), missing
    percentile fields, and missing memory checkpoints are treated as failures so
    incomplete or broken benchmark runs can never pass silently.
    """
    failures: list[str] = []
    notes: list[str] = []

    if current.get("os") != baseline.get("os") or current.get("arch") != baseline.get("arch"):
        notes.append(
            f"note: platform differs (current={current.get('os')}/{current.get('arch')} "
            f"baseline={baseline.get('os')}/{baseline.get('arch')})"
        )
    if current.get("messages") != baseline.get("messages"):
        notes.append(
            f"note: corpus size differs (current={current.get('messages')} "
            f"baseline={baseline.get('messages')})"
        )

    cur_metrics = current.get("metrics")
    base_metrics = baseline.get("metrics")
    if not isinstance(base_metrics, dict) or not base_metrics:
        failures.append("FAIL invalid_baseline: baseline report contains no latency metrics")
        base_metrics = {}
    if not isinstance(cur_metrics, dict) or not cur_metrics:
        failures.append("FAIL missing_metrics: current report contains no latency metrics")
        cur_metrics = {}

    for metric in LATENCY_METRICS:
        if metric not in base_metrics:
            continue
        if metric not in cur_metrics or not isinstance(cur_metrics[metric], dict):
            failures.append(f"FAIL missing_metric: `{metric}` missing from current report")
            continue
        cur_entry = cur_metrics[metric]
        base_entry = base_metrics[metric]
        cur_n = cur_entry.get("n")
        if not isinstance(cur_n, int) or isinstance(cur_n, bool) or cur_n <= 0:
            failures.append(f"FAIL empty_samples: `{metric}.n` must be > 0 (got {cur_n!r})")
            continue
        for stat in ("p50_ms", "p95_ms"):
            raw_base = base_entry.get(stat)
            raw_cur = cur_entry.get(stat)
            if not isinstance(raw_base, (int, float)) or isinstance(raw_base, bool):
                failures.append(f"FAIL invalid_baseline: `{metric}.{stat}` missing in baseline")
                continue
            if not isinstance(raw_cur, (int, float)) or isinstance(raw_cur, bool):
                failures.append(f"FAIL missing_metric: `{metric}.{stat}` missing in current report")
                continue
            base_val = float(raw_base)
            cur_val = float(raw_cur)
            delta = cur_val - base_val
            allowed = max(base_val * (1.0 + latency_pct), base_val + latency_floor_ms)
            if cur_val > base_val * (1.0 + latency_pct) and delta > latency_floor_ms:
                pct = (delta / base_val * 100.0) if base_val > 0 else float("inf")
                failures.append(
                    f"FAIL {metric}.{stat}: {cur_val:.2f} ms > limit {allowed:.2f} ms "
                    f"(baseline {base_val:.2f} ms, +{delta:.2f} ms / +{pct:.1f}%)"
                )

    cur_mem = current.get("memory_mb")
    base_mem = baseline.get("memory_mb")
    if not isinstance(base_mem, dict):
        failures.append("FAIL invalid_baseline: baseline report missing `memory_mb`")
        base_mem = {}
    if not isinstance(cur_mem, dict):
        failures.append("FAIL missing_memory: current report missing `memory_mb`")
        cur_mem = {}

    for key in MEMORY_KEYS:
        raw_base = base_mem.get(key)
        raw_cur = cur_mem.get(key)
        if not isinstance(raw_base, (int, float)) or isinstance(raw_base, bool) or float(raw_base) <= 0.0:
            failures.append(f"FAIL invalid_baseline: `memory_mb.{key}` missing or non-positive in baseline")
            continue
        if not isinstance(raw_cur, (int, float)) or isinstance(raw_cur, bool) or float(raw_cur) <= 0.0:
            failures.append(f"FAIL missing_memory: `memory_mb.{key}` missing or non-positive in current report")
            continue
        base_val = float(raw_base)
        cur_val = float(raw_cur)
        margin = max(base_val * memory_pct, memory_floor_mb)
        limit = base_val + margin
        if cur_val > limit:
            delta = cur_val - base_val
            pct = (delta / base_val) * 100.0
            failures.append(
                f"FAIL memory_mb.{key}: {cur_val:.1f} MB > limit {limit:.1f} MB "
                f"(baseline {base_val:.1f} MB, +{delta:.1f} MB / +{pct:.1f}%)"
            )

    return failures, notes


def format_markdown(
    current: dict[str, Any],
    baseline: dict[str, Any] | None = None,
    failures: list[str] | None = None,
    notes: list[str] | None = None,
) -> str:
    lines: list[str] = []
    lines.append(
        f"# Moonmail Bench: {current.get('label', 'run')} "
        f"({current.get('messages', 0)} messages, {current.get('os')}/{current.get('arch')})"
    )
    lines.append("")
    lines.append("## Latency (ms)")
    lines.append("")
    if baseline is not None:
        lines.append("| Metric | n | p50 | Base p50 | p95 | Base p95 | Max |")
        lines.append("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    else:
        lines.append("| Metric | n | p50 | p95 | p99 | Max | Mean |")
        lines.append("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")

    cur_metrics = current.get("metrics", {})
    base_metrics = baseline.get("metrics", {}) if baseline else {}
    for metric in LATENCY_METRICS:
        if metric not in cur_metrics:
            continue
        m = cur_metrics[metric]
        if baseline is not None:
            bm = base_metrics.get(metric, {})
            bp50 = f"{bm['p50_ms']:.2f}" if "p50_ms" in bm else "-"
            bp95 = f"{bm['p95_ms']:.2f}" if "p95_ms" in bm else "-"
            lines.append(
                f"| `{metric}` | {m['n']} | {m['p50_ms']:.2f} | {bp50} | "
                f"{m['p95_ms']:.2f} | {bp95} | {m['max_ms']:.2f} |"
            )
        else:
            lines.append(
                f"| `{metric}` | {m['n']} | {m['p50_ms']:.2f} | {m['p95_ms']:.2f} | "
                f"{m['p99_ms']:.2f} | {m['max_ms']:.2f} | {m['mean_ms']:.2f} |"
            )

    lines.append("")
    lines.append("## Memory (MiB RSS)")
    lines.append("")
    cm = current.get("memory_mb", {})
    if baseline is not None:
        bm = baseline.get("memory_mb", {})
        lines.append("| Point | Current (MiB) | Baseline (MiB) | Delta |")
        lines.append("| --- | ---: | ---: | ---: |")
        for key in MEMORY_KEYS:
            cv = float(cm.get(key, 0.0))
            bv = float(bm.get(key, 0.0))
            lines.append(f"| `{key}` | {cv:.1f} | {bv:.1f} | {cv - bv:+.1f} |")
    else:
        lines.append("| Point | MiB |")
        lines.append("| --- | ---: |")
        for key in MEMORY_KEYS:
            lines.append(f"| `{key}` | {float(cm.get(key, 0.0)):.1f} |")

    if notes:
        lines.append("")
        lines.extend(notes)
    if failures is not None:
        lines.append("")
        if failures:
            lines.extend(failures)
        else:
            lines.append("PASS: all latency and memory checks within baseline thresholds.")
    return "\n".join(lines) + "\n"


def run_self_test() -> int:
    base = {
        "schema_version": 1,
        "label": "base",
        "os": "macos",
        "arch": "aarch64",
        "messages": 2000,
        "memory_mb": {"start_mb": 100.0, "peak_mb": 140.0, "rest_mb": 120.0},
        "metrics": {
            "click_select_ms": {"n": 60, "p50_ms": 5.0, "p95_ms": 12.0, "p99_ms": 15.0, "max_ms": 18.0, "mean_ms": 6.0},
            "list_page_ms": {"n": 100, "p50_ms": 3.0, "p95_ms": 6.0, "p99_ms": 7.0, "max_ms": 8.0, "mean_ms": 3.5},
        },
    }
    # Small noise within floor passes.
    within = json.loads(json.dumps(base))
    within["metrics"]["click_select_ms"]["p50_ms"] = 6.5
    within["memory_mb"]["rest_mb"] = 140.0
    fails, _ = compare_reports(within, base)
    assert not fails, f"expected pass, got {fails}"

    # Latency regression above 10% and 2ms floor fails.
    slow = json.loads(json.dumps(base))
    slow["metrics"]["click_select_ms"]["p95_ms"] = 16.0
    fails, _ = compare_reports(slow, base)
    assert any("click_select_ms.p95_ms" in f for f in fails), f"expected latency fail, got {fails}"

    # Memory regression above max(5%, 25 MB) fails.
    bloated = json.loads(json.dumps(base))
    bloated["memory_mb"]["peak_mb"] = 170.0
    fails, _ = compare_reports(bloated, base)
    assert any("memory_mb.peak_mb" in f for f in fails), f"expected memory fail, got {fails}"

    # Worst-of-N merge takes max of each metric.
    merged = merge_baselines([base, slow, bloated], "merged")
    assert merged["metrics"]["click_select_ms"]["p95_ms"] == 16.0
    assert merged["memory_mb"]["peak_mb"] == 170.0

    # Incomplete / empty reports must FAIL, never silently pass.
    missing_metric = json.loads(json.dumps(base))
    del missing_metric["metrics"]["list_page_ms"]
    fails, _ = compare_reports(missing_metric, base)
    assert any("missing_metric" in f for f in fails), f"expected missing_metric fail, got {fails}"

    empty_samples = json.loads(json.dumps(base))
    empty_samples["metrics"]["click_select_ms"]["n"] = 0
    fails, _ = compare_reports(empty_samples, base)
    assert any("empty_samples" in f for f in fails), f"expected empty_samples fail, got {fails}"

    missing_p95 = json.loads(json.dumps(base))
    del missing_p95["metrics"]["click_select_ms"]["p95_ms"]
    fails, _ = compare_reports(missing_p95, base)
    assert any("click_select_ms.p95_ms" in f for f in fails), f"expected missing p95 fail, got {fails}"

    missing_mem = json.loads(json.dumps(base))
    del missing_mem["memory_mb"]["rest_mb"]
    fails, _ = compare_reports(missing_mem, base)
    assert any("missing_memory" in f for f in fails), f"expected missing_memory fail, got {fails}"

    print("bench_compare.py self-test: PASS")
    return 0


def parse_args(argv: list[str]) -> argparse.Namespace:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--label", default="local", help="Label for this benchmark run")
    ap.add_argument("--messages", type=int, default=2000, help="Synthetic corpus message count")
    ap.add_argument("--clicks", type=int, default=60, help="Click-select iterations")
    ap.add_argument("--pages", type=int, default=100, help="List-page query iterations")
    ap.add_argument("--out", type=Path, help="Output JSON path (default: target/bench/<label>.json)")
    ap.add_argument("--report", type=Path, help="Existing run JSON to evaluate instead of running")
    ap.add_argument("--compare", type=Path, help="Baseline JSON to compare against")
    ap.add_argument("--merge", nargs="+", type=Path, help="Merge multiple run JSONs into a baseline")
    ap.add_argument("--bin", type=Path, help="Path to prebuilt moonmail-bench binary")
    ap.add_argument("--debug", action="store_true", help="Run debug build instead of --release")
    ap.add_argument("--latency-pct", type=float, default=0.10, help="Max relative latency regression (default 0.10)")
    ap.add_argument("--latency-floor-ms", type=float, default=2.0, help="Min absolute latency regression floor in ms")
    ap.add_argument("--memory-pct", type=float, default=0.05, help="Max relative memory regression (default 0.05)")
    ap.add_argument("--memory-floor-mb", type=float, default=25.0, help="Min absolute memory regression floor in MiB")
    ap.add_argument("--self-test", action="store_true", help="Run built-in comparison math tests")
    return ap.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    if args.self_test:
        return run_self_test()

    if args.merge:
        if not args.out:
            print("bench_compare.py: --merge requires --out <baseline.json>", file=sys.stderr)
            return 2
        reports = [load_json(p) for p in args.merge]
        merged = merge_baselines(reports, args.label)
        save_json(args.out, merged)
        print(f"Wrote merged baseline ({len(reports)} runs) to {args.out}")
        return 0

    if args.report:
        current = load_json(args.report)
        out_path = args.out or args.report
    else:
        out_path = args.out or (moonmail_root() / "target" / "bench" / f"{args.label}.json")
        current = run_benchmark(
            label=args.label,
            messages=args.messages,
            clicks=args.clicks,
            pages=args.pages,
            out_path=out_path,
            release=not args.debug,
            binary=args.bin,
        )

    baseline = load_json(args.compare) if args.compare else None
    failures: list[str] | None = None
    notes: list[str] | None = None
    if baseline is not None:
        failures, notes = compare_reports(
            current,
            baseline,
            latency_pct=args.latency_pct,
            latency_floor_ms=args.latency_floor_ms,
            memory_pct=args.memory_pct,
            memory_floor_mb=args.memory_floor_mb,
        )

    md = format_markdown(current, baseline, failures, notes)
    md_path = out_path.with_suffix(".md")
    md_path.parent.mkdir(parents=True, exist_ok=True)
    md_path.write_text(md, encoding="utf-8")
    print(md, end="")

    if failures:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
