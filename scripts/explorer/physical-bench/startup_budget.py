#!/usr/bin/env python3
"""Check raw paired startup reports. Loader-only mode never issues a native verdict."""

import argparse
import json
import math
import re
import sys
from pathlib import Path

from starter_startup import summarize


LABELS = ("baseline", "candidate")
LOADER = ("launch_to_open_ack", "open", "reload")
NATIVE = (
    "workspace_loaded_ms", "first_view_built_ms", "control_ready_ms",
    "first_gpu_commit_ms", "shown_commit_ms", "first_usable_frame_ms", "first_positive_present_ms",
)
TARGET_MS = 100


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(value):
    require(isinstance(value, str) and re.fullmatch("[a-f0-9]{64}", value), "bad digest")


def positive(value):
    return type(value) in (int, float) and math.isfinite(value) and value > 0


def check_pairs(name, hashes, pairs, native, failures):
    for label in LABELS:
        digest(hashes[label])
    require(hashes["baseline"] != hashes["candidate"], "identical executable digests")
    require(isinstance(pairs, list) and len(pairs) >= 10, "need at least ten complete pairs")
    metrics = NATIVE if native else LOADER
    rows = []
    for index, pair in enumerate(pairs):
        require(set(pair) == set(LABELS), "incomplete pair")
        row = {}
        for label in LABELS:
            sample = pair[label]
            where = f"{name} pair {index} {label}"
            require(all(positive(sample[key]) for key in metrics), f"{where}: invalid timing")
            if native:
                # An unshown drawable can commit before the control is ready.
                # Only the first presented drawable must follow readiness.
                require(sample["first_gpu_commit_ms"] <= sample["shown_commit_ms"],
                        f"{where}: first commit after shown commit")
                # The probe checks commit entry against GPU end. CPU return
                # timestamps can lag even presentation, so order them separately.
                require(sample["control_ready_ms"] <= sample["shown_commit_ms"],
                        f"{where}: shown commit before readiness")
                stamps = [sample[k] for k in NATIVE
                          if k not in ("first_gpu_commit_ms", "shown_commit_ms")]
                require(stamps == sorted(stamps), f"{where}: inconsistent frame order")
                presented = sample["first_positive_present_ms"]
                start, duration = sample["idle_start_ms"], sample["idle_duration_ms"]
                require(positive(start) and start >= presented + 3000
                        and positive(duration) and duration >= 6000, f"{where}: short idle sample")
                frames = sample["idle_frames"]
                require(type(frames) is int and frames >= 0, f"{where}: missing idle count")
                if frames and label == "candidate":
                    failures.append(f"{where}: {frames} idle frames")
            else:
                require(sample["open"] <= sample["launch_to_open_ack"], f"{where}: ack before open")
            row[label] = {key: sample[key] for key in metrics}
        rows.append(row)
    summary = summarize(rows, LABELS)
    for key in metrics:
        base = summary["baseline"][key]
        candidate = summary["candidate"][key]
        delta = summary["candidate_minus_baseline"][key]
        # Paired center controls for host drift. Compare tails independently
        # since a slow baseline and a slow candidate can land in different pairs.
        if delta["p50"] > max(0.25, 0.05 * base["p50"]):
            failures.append(f"{name} {key}: paired median regression")
        if candidate["p95"] - base["p95"] > max(1.0, 0.15 * base["p95"]):
            failures.append(f"{name} {key}: p95 regression")
        if native and key in ("first_usable_frame_ms", "first_gpu_commit_ms", "first_positive_present_ms"):
            for quantile in ("p50", "p95"):
                if candidate[quantile] >= TARGET_MS:
                    failures.append(f"{name} {key}: {quantile} must be <{TARGET_MS} ms")
    return summary


def evaluate(report, loader=False):
    failures = []
    summaries = {}
    idle = {}
    if loader:
        name = report["workload"]
        require(name in ("minimal", "starter"), "unknown loader workload")
        digest(report[f"{name}_sha256"])
        require(report["system"] and report["machine"], "missing loader host")
        for phase in ("cold", "warm"):
            digest(report["work"][phase]["sha256"])
        summaries[name] = check_pairs(
            name, report["binary_sha256"], report["timing"]["samples_ms"], False, failures
        )
    else:
        require(report["workload"] == "minimal", "expected minimal native fixture")
        digest(report["minimal_sha256"])
        hardware = report["hardware"]
        require(hardware["screen_locked"] is False and any(
            d["active"] is True and d["asleep"] is False for d in hardware["displays"]
        ), "missing active display")
        for backend in ("gpui", "rune"):
            run = report[backend]
            summaries[backend] = check_pairs(
                backend, run["binary_sha256"], run["pairs"], True, failures
            )
            idle[backend] = {
                label: sum(pair[label]["idle_frames"] for pair in run["pairs"])
                for label in LABELS
            }
    return {
        "scope": "loader only" if loader else "native minimal",
        "summary_ms": summaries,
        "idle_frames": idle if not loader else None,
        "failures": failures,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--loader", type=Path)
    mode.add_argument("--native", type=Path)
    args = parser.parse_args()
    try:
        report = json.loads((args.loader or args.native).read_text())
        result = evaluate(report, loader=args.loader is not None)
        print(json.dumps(result, indent=2, allow_nan=False))
    except (OSError, ValueError, KeyError, TypeError, OverflowError) as error:
        parser.error(f"incomplete or invalid evidence: {error}")
    return int(bool(result["failures"]))


if __name__ == "__main__":
    sys.exit(main())
