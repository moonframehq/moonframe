#!/usr/bin/env python3
"""Reproduce moonframe.dev/lumen on Linux. Requires Python 3.10+, Git, tar,
Rust 1.100.1, Bubblewrap, and the five external agent binaries on PATH.

The build downloads public source and Cargo dependencies. The actual agents
run only against local scripted providers in the pinned suite's sandbox.
"""
import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
from statistics import median
import subprocess
import sys
import tempfile

SHEPRD = "87e4f1afc6d7d87516c94ed686f46f7f4291a80b"
FX_BINARY = "eb30e1246d8dd1b3a14441ae27c9c5584b9ff33d54a5ecfea904532090c35e9f"
AGENTS = ("lumen", "pi", "codex", "claude", "opencode", "fx")
RUNS = 5
METRICS = ("total_ms", "turns_ms", "cpu_ms", "idle_pss_mib")


def run(*command, cwd, **kwargs):
    print("+", *command, file=sys.stderr, flush=True)
    subprocess.run(command, cwd=cwd, check=True, **kwargs)


def build(source):
    # Work from an exact Git object, independent of the caller's checkout.
    repo = source / "objects.git"
    run("git", "init", "--bare", "--quiet", repo, cwd=source)
    run("git", "fetch", "--quiet", "--depth=1", "--no-tags",
        "https://github.com/sheprd-labs/sheprd.git", SHEPRD, cwd=repo)
    with tempfile.TemporaryFile() as archive:
        run("git", "archive", SHEPRD, cwd=repo, stdout=archive)
        archive.seek(0)
        run("tar", "-xf", "-", cwd=source, stdin=archive)
    target = Path(os.environ.get("CARGO_TARGET_DIR", source / "target")).resolve()
    run("cargo", "build", "--locked", "--release", "--target-dir", target,
        "-p", "sheprd-acp", "--bin", "sheprd-acp", "--features", "lumen", cwd=source)
    return target / "release/sheprd-acp"


def evaluate(source, helper, out, tasks, rounds, name):
    args = [sys.executable, "-B", "scripts/eval_harness.py", "--helper", helper, "--openai-fixture"]
    for agent in AGENTS:
        args.extend(["--agent", agent])
    for task in tasks:
        args.extend(["--task", task])
    results = out / f"{name}.json"
    with (out / f"{name}.md").open("x") as report:
        run(*args, "--runs", str(rounds), "--timeout", "120", "--json", results,
            cwd=source, stdout=report)
    rows = json.loads(results.read_text())["rows"]
    expected = {(a, t, n) for a in AGENTS for t in tasks for n in range(1, rounds + 1)}
    actual = {(r["agent"], r["task"], r["run"]) for r in rows if r["status"] == "pass"}
    if actual != expected or len(rows) != len(expected):
        raise ValueError(f"Incomplete comparison. See {results} for skipped or failed runs.")
    for row in rows:
        wire = "messages-adapter" if row["agent"] == "claude" else "responses"
        if row["lane"] != "offline" or row["wire"] != wire:
            raise ValueError("Unexpected provider route.")
        if row["task"] == "long" and (row["turns"] != 100 or row["requests"] != 100
                                      or row["tool_calls"] or row["resources"]["swapped"]):
            raise ValueError("Incomplete or swapped measurement.")
    return rows


def write_csv(path, rows):
    with path.open("x", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(["agent", "binary_fingerprint", "helper_fingerprint", "run",
                         "status", "turns", "startup_ms", "turns_ms", "total_ms",
                         "cpu_ms", "idle_pss_mib", "peak_pss_mib", "request_bytes"])
        for r in rows:
            stats = r["resources"]
            writer.writerow([r["agent"], r["version"], r["helper"], r["run"],
                             r["status"], r["turns"], r["startup_ms"], r["elapsed_ms"],
                             round(r["startup_ms"] + r["elapsed_ms"], 3),
                             stats["cpu_ms"], stats["idle_mib"], stats["peak_mib"],
                             r["prompt_bytes"]])


def summarize(path):
    with path.open(newline="") as file:
        rows = list(csv.DictReader(file))
    keys = {(r["agent"], int(r["run"])) for r in rows}
    expected = {(a, n) for a in AGENTS for n in range(1, RUNS + 1)}
    if keys != expected or len(rows) != len(expected):
        raise ValueError("Expected five unique runs per agent.")
    for r in rows:
        if r["status"] != "pass" or r["turns"] != "100":
            raise ValueError("All runs must pass all 100 turns.")
        for key in (*METRICS, "startup_ms"):
            r[key] = float(r[key])
            if not math.isfinite(r[key]) or r[key] < 0:
                raise ValueError(f"Missing or invalid measurement for {key}.")
        if abs(r["total_ms"] - r["startup_ms"] - r["turns_ms"]) > .001:
            raise ValueError("Total must include startup and turns.")
    print("agent", *METRICS, sep="\t")
    for agent in AGENTS:
        group = [r for r in rows if r["agent"] == agent]
        total, turns, cpu, ram = [median(r[m] for r in group) for m in METRICS]
        print(agent, round(total), round(turns), round(cpu), f"{ram:.1f}", sep="\t")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--summary", type=Path, metavar="CSV",
                      help="recompute the chart from runs.csv without building or using the network")
    mode.add_argument("--evals", action="store_true",
                      help="also test streaming, cancellation, file reads and resume after timing")
    args = parser.parse_args()
    if args.summary:
        summarize(args.summary)
        return
    if not sys.platform.startswith("linux"):
        parser.error("Running the suite requires Linux. Use --summary for saved results.")
    for name in ("git", "tar", "cargo", "bwrap", *AGENTS[1:]):
        if not shutil.which(name):
            parser.error(f"Missing {name} on PATH")
    if hashlib.sha256(Path(shutil.which("fx")).read_bytes()).hexdigest() != FX_BINARY:
        parser.error("Expected Vercel Labs fx v0.0.21 for Linux x86-64")
    out = Path(tempfile.mkdtemp(prefix="lumen-results-", dir=Path.cwd()))
    print(f"Sheprd {SHEPRD}\nResults in {out}", flush=True)
    with tempfile.TemporaryDirectory(prefix="lumen-build-") as temp:
        source = Path(temp).resolve()
        helper = build(source)
        rows = evaluate(source, helper, out, ["long"], RUNS, "benchmark")
        write_csv(out / "runs.csv", rows)
        summarize(out / "runs.csv")
        if args.evals:
            evaluate(source, helper, out, ["stream", "cancel", "tool", "resume"], 1, "evals")
            print("All 24 additional offline evaluations passed.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        sys.exit(str(exc))
