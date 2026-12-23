#!/usr/bin/env python3
"""Paired, instrumented minimal launches on a dedicated physical Mac only.

This opens windows. Never run on a working desktop. Does not wake the screen.
"""

import argparse
import json
import os
import sys
import tempfile
from pathlib import Path

import run_physical_bench as bench
import starter_startup as starter
import startup_profile as profiler


def display_state():
    hardware = bench.collect_hardware()
    if profiler.is_screen_locked() is not False or not any(
        d["active"] and not d["asleep"] for d in hardware["displays"]
    ):
        raise RuntimeError("need an already awake, unlocked physical display")
    return hardware


def compare(backend, binaries, probe, app, out, pairs):
    def hashes():
        return {name: bench.sha256_file(path) for name, path in binaries.items()}

    before = hashes()
    rows = []
    # Keep idle frame counts out of the millisecond distributions.
    for i in range(-1, pairs):
        row = {}
        order = list(binaries)
        if i % 2:
            order.reverse()
        for name in order:
            if profiler.is_screen_locked() is not False:
                raise RuntimeError("screen locked or session unknown")
            row[name] = profiler.run_trial(
                backend, binaries[name], probe, app, out / f"{backend}-{i}-{name}",
                observe_idle=True,
            )
        if i >= 0:
            rows.append(row)
    if before != hashes():
        raise ValueError("binary changed during comparison")
    return {"binary_sha256": before, "pairs": rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dedicated-physical-mac", action="store_true", required=True)
    parser.add_argument("--out", type=Path, required=True, help="new output directory")
    parser.add_argument("--pairs", type=int, default=10)
    for backend in ("gpui", "rune"):
        parser.add_argument(f"--baseline-{backend}", required=True, type=Path)
        parser.add_argument(f"--{backend}", required=True, type=Path)
    args = parser.parse_args()
    if sys.platform != "darwin" or args.pairs < 10:
        parser.error("requires macOS and at least ten pairs")
    hardware = display_state()
    out = args.out.resolve()
    out.mkdir(mode=0o700)
    probe = bench.build_probe_dylib(out)
    with tempfile.TemporaryDirectory(dir=out) as folder:
        app = bench.stage_minimal_app(Path(folder))
        source = starter.source_digest(app, minimal=True)
        report = {"hardware": hardware, "workload": "minimal", "minimal_sha256": source}
        for backend in ("gpui", "rune"):
            binaries = {
                "baseline": getattr(args, f"baseline_{backend}").resolve(strict=True),
                "candidate": getattr(args, backend).resolve(strict=True),
            }
            report[backend] = compare(backend, binaries, probe, app, out, args.pairs)
            if source != starter.source_digest(app, minimal=True):
                raise ValueError("minimal fixture changed")
            if display_state()["displays"] != hardware["displays"]:
                raise ValueError("display configuration changed")
        report["load_after"] = os.getloadavg()
        (out / "native.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    main()
