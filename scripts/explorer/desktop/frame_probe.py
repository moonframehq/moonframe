"""Replay Desktop 19 guest pixel observations, wake counters and peer recovery."""

import argparse
import csv
from pathlib import Path
import sys

from desktop_report import HERE, RAW, builds, check_launch, check_trace, provider_samples
from desktop_report import read, require, summary

sys.path.insert(0, str(HERE.parent / "desktop-reveal"))
from verify_recovery import ORDER, check_reveal, color, validate

HEADER = ("arm", "phase", "metric", "unit", "n", "p50", "p95", "p99", "over_8.33_ms", "status")


def distribution(arm, phase, metric, values, unit="ms"):
    require(values, f"missing {arm} {phase} {metric}")
    _, _, n, _, p50, p95, p99, _ = summary(arm, metric, values)
    over = sum(v > 8.33 for v in values) if unit == "ms" else ""
    return arm, phase, metric, unit, n, p50, p95, p99, over, "observed"


def pixels(arm, clicks):
    for phase, initial in (("first_click", True), ("warm", False)):
        group = [t for i, t in clicks if (i == 0) == initial]
        for key in ("first", "near"):
            yield distribution(arm, phase, "post_to_" + key + "_pixel", [t[key] for t in group])
        for metric in ("input_to_draw", "input_to_presentation"):
            yield arm, phase, metric, "ms", "", "", "", "", "", "unavailable"


def inbox(samples):
    for (host, active, stalled), data in sorted(samples.items()):
        arm = f"{host}-{'active' if active else 'quiet'}-{'blocked' if stalled else 'done'}"
        launches = [t for (_, i), t in data.items() if i == -1]
        for field, metric in (("interrupt", "interrupt_wakes"), ("package", "package_wakes"),
                              ("complete", "complete_window_samples")):
            yield distribution(arm, "idle", metric, [t[field] for t in launches], "count")
        if active:
            yield distribution(arm, "inspection", "stale_replies",
                               [t["stale"] for t in launches], "count")
        yield from pixels(arm, [(i, t) for (_, i), t in data.items() if i >= 0])


def recovery(raw, binaries):
    require(builds(raw) == binaries, "different reveal builds")
    rows = read(raw / "paired.jsonl")
    require(len(rows) == len(ORDER), "missing or extra reveal launch")
    previous = 0
    processes = set()
    for row, (host, blocked) in zip(rows, ORDER):
        require(row["host"] == host and row["blocked"] is blocked and row["block"] == 0
                and row["sha256"] == binaries[host], "wrong reveal arm or build")
        check_launch(row, processes)
        require(previous < min(row["visible"], row["waiting"])
                and row["visible"] < row["windows"][0]["us"], "overlapping reveal launches")
        for window in [*row["windows"], *row["focus"], row["revealed"]]:
            require(type(window["front"]) is bool and type(window["us"]) is int
                    and all(type(c) is int and 0 <= c <= 255 for c in window["rgb"]),
                    "invalid window observation")
        reveal = row["reveal"]
        for sample in reveal["samples"]:
            require(len(sample) == 6 and all(type(v) is int for v in sample)
                    and all(0 <= v <= 255 for v in sample[3:]), "invalid display sample")
        timings = list(validate(row))
        for trace in row["traces"]:
            check_trace(trace)
            require(previous < trace["frames"][0][0], "overlapping reference")
            previous = trace["frames"][-1][0]
        check_reveal(row)
        previous = row["revealed"]["us"]
        arm = f"{host}-peer-{'blocked' if blocked else 'done'}"
        clicks = [(i, {k: t[k] / 1000 for k in ("first", "near")})
                  for i, t in enumerate(timings)]
        yield from pixels(arm, clicks)
        stale = sum(q[3] for t in row["traces"] for q in t["requests"])
        yield distribution(arm, "inspection", "stale_replies", [stale], "count")
        covered = color(row["windows"][-1])
        yield arm, "covered", "after_ack", "state", 1, "", "", "", "", covered
        yield arm, "covered", "hidden_redraws", "count", "", "", "", "", "", "unavailable"
        # These delayed snapshots only confirm recovery. Their scheduled
        # capture intervals are not latency samples.
        yield arm, "reveal", "display", "state", len(reveal["samples"]), "", "", "", "", "done"


def report(root):
    samples, binaries, _ = provider_samples(root / "desktop")
    return [*inbox(samples), *recovery(root / "desktop-reveal", binaries)]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--raw", type=Path, default=RAW.parent,
                        help="campaign directory containing desktop/ and desktop-reveal/")
    args = parser.parse_args()
    try:
        rows = report(args.raw)
    except (OSError, ValueError, KeyError, TypeError, IndexError, OverflowError) as error:
        parser.error(f"invalid campaign in {args.raw}: {error}")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(HEADER)
    writer.writerows(rows)
