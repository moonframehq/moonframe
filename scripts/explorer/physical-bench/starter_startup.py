#!/usr/bin/env python3
"""Fresh-process Starter loader profiles and alternating release comparisons.

POSIX only. This driver never starts a desktop renderer or provider.
"""

import argparse
import hashlib
import json
import math
import os
import platform
import re
import select
import statistics
import subprocess
import tempfile
import time
from pathlib import Path


REPO = Path(__file__).resolve().parents[3]
APP = REPO / "app"
MARK = re.compile(r"^moonframe_startup stage=(\S+) ms=([0-9.]+) wall_us=\d+$")
# Ordered milestones from the process's first open, including the newly
# isolated discovery and rule application intervals.
STAGES = (
    ("starter_open", None),
    ("workspace_load_start", "workspace_setup"),
    ("workspace_style_words", "style_words"),
    ("workspace_component_discovery", "component_discovery"),
    ("workspace_sources", "read_filter_words"),
    ("workspace_component_metadata", "component_metadata"),
    ("workspace_catalogue", "component_rules"),
    ("workspace_scopes_demos", "scopes_demos"),
    ("workspace_shell", "shell"),
    ("workspace_mod_discovery", "mod_discovery"),
    ("workspace_mods_instances", "mods_instances"),
    ("workspace_load_done", "settle_report"),
)


def stages(log):
    marks = []
    for line in log.splitlines():
        if not line.startswith("moonframe_startup "):
            continue
        match = MARK.fullmatch(line)
        if not match:
            raise ValueError(f"malformed startup mark: {line}")
        marks.append((match[1], float(match[2])))
    if [name for name, _ in marks] != [name for name, _ in STAGES]:
        raise ValueError(f"incomplete or reordered startup trace: {marks}")
    result = {}
    previous = marks[0][1]
    for (_, label), (_, timestamp) in zip(STAGES, marks):
        if not math.isfinite(timestamp) or timestamp < previous:
            raise ValueError("invalid monotonic stage timestamp")
        if label is not None:
            result[label] = timestamp - previous
        previous = timestamp
    return result


def digest(value):
    return hashlib.sha256(
        json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def source_digest(app, minimal=False):
    files = {}
    for path in sorted(app.rglob("*")):
        if path.is_file() and path.suffix in (".luau", ".ftl"):
            files[str(path.relative_to(app))] = hashlib.sha256(
                path.read_bytes()
            ).hexdigest()
    if minimal:
        if set(files) != {"main.luau", "style.luau"}:
            raise ValueError("unexpected minimal app inputs")
    elif "main.luau" not in files or "mods/explorer/main.luau" not in files:
        raise ValueError("expected the repository Starter app")
    return digest(files)


def work_signature(result, minimal=False):
    signature = {}
    for phase in ("cold", "warm"):
        work = result[phase]
        if not isinstance(work.get("stylesheet"), str) or not work["stylesheet"]:
            raise ValueError(f"{phase}: missing merged stylesheet")
        names = [entry[0] for entry in work["catalogue"]]
        if minimal:
            # The existing release example prints Debug nodes. Stay within
            # one node so a disabled button cannot borrow a sibling's action.
            tick = re.search(
                r'local_message: true, [^{}]*role: "button", name: "Tick 0", '
                r'[^{}]*disabled: false',
                work["nodes"],
            )
            if names or work["mods"] or work["views"] <= 0 or not tick:
                raise ValueError(f"{phase}: missing minimal local control or extra work")
        elif names != sorted(set(names)) or "tabbed" not in names:
            raise ValueError(f"{phase}: missing or unordered catalogue")
        elif "explorer" not in work["mods"] or work["views"] <= 0:
            raise ValueError(f"{phase}: missing Starter work")
        signature[phase] = {
            "sha256": digest(work),
            "components": len(names),
            "mods": len(work["mods"]),
            "views": work["views"],
            "owners": len(work["owners"]),
        }
    return signature


def sample(binary, app, home, profile, minimal=False):
    env = {
        key: value
        for key, value in os.environ.items()
        if not key.startswith("MOONFRAME_")
    }
    env.update(
        HOME=str(home),
        XDG_CONFIG_HOME=str(home / "config"),
        XDG_CACHE_HOME=str(home / "cache"),
        XDG_STATE_HOME=str(home / "state"),
        XDG_DATA_HOME=str(home / "data"),
        MOONFRAME_LANG="en-US",
        TZ="UTC",
    )
    if profile:
        env["MOONFRAME_STARTUP_LOG"] = "1"
    # The diagnostic stream cannot fill a pipe before the acknowledgement.
    with tempfile.TemporaryFile() as log:
        start = time.monotonic_ns()
        with subprocess.Popen(
            [str(binary), str(app)],
            cwd=home,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=log,
            bufsize=0,
        ) as child:
            try:
                if not select.select([child.stdout], [], [], 30)[0]:
                    raise TimeoutError(f"{binary}: timed out opening Starter")
                marker = child.stdout.read(1)
                launch_ns = time.monotonic_ns() - start
                raw, _ = child.communicate(timeout=30)
            except BaseException:
                child.kill()
                child.wait()
                raise
        log.seek(0)
        diagnostics = log.read().decode(errors="replace")
    if child.returncode or marker != b"!":
        raise RuntimeError(
            f"{binary}: exit={child.returncode}, marker={marker!r}\n{diagnostics}"
        )
    result = json.loads(raw)
    signature = work_signature(result, minimal)
    if profile:
        return stages(diagnostics), signature
    if "moonframe_startup " in diagnostics:
        raise ValueError("instrumentation unexpectedly enabled during timing")
    for key in ("open_ns", "reload_ns"):
        if type(result[key]) is not int or result[key] <= 0:
            raise ValueError(f"invalid duration for {key}")
    return {
        "launch_to_open_ack": launch_ns / 1e6,
        "open": result["open_ns"] / 1e6,
        "reload": result["reload_ns"] / 1e6,
    }, signature


def distribution(values):
    """Median and nearest-rank tails. Keep outliers in the raw results."""
    ordered = sorted(values)
    if not ordered or not all(math.isfinite(x) for x in ordered):
        raise ValueError("empty or non-finite sample")
    return {
        "n": len(ordered),
        "p50": statistics.median(ordered),
        "p95": ordered[math.ceil(0.95 * len(ordered)) - 1],
        "p99": ordered[math.ceil(0.99 * len(ordered)) - 1],
        "max": ordered[-1],
    }


def summarize(rows, labels):
    metrics = tuple(rows[0][labels[0]])
    result = {}
    for label in labels:
        result[label] = {
            metric: distribution([row[label][metric] for row in rows])
            for metric in metrics
        }
    if len(labels) == 2:
        result["candidate_minus_baseline"] = {
            metric: distribution(
                [row["candidate"][metric] - row["baseline"][metric] for row in rows]
            )
            for metric in metrics
        }
    return result


def run_pairs(binaries, count, run, expected=None):
    """One discarded warm-up per binary, then AB/BA pairs."""
    labels = tuple(binaries)
    rows = []
    for index in range(-1, count):
        order = labels if index % 2 == 0 else labels[::-1]
        row = {}
        for label in order:
            values, signature = run(binaries[label])
            if expected is None:
                expected = signature
            elif signature != expected:
                raise ValueError(
                    f"work changed in {label}, round {index}: "
                    f"{signature} != {expected}"
                )
            row[label] = values
        if index >= 0:
            rows.append(row)
    return {
        "summary_ms": summarize(rows, labels),
        "samples_ms": rows,
    }, expected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--pairs", type=int, default=40)
    parser.add_argument("--profiles", type=int, default=10)
    parser.add_argument("--minimal", action="store_true", help="Use the physical Tick fixture")
    args = parser.parse_args()
    if args.pairs < 2 or args.profiles < 1:
        parser.error("use at least two timing rounds and one profile round")
    binaries = {"baseline": args.baseline.resolve(strict=True)}
    if args.candidate:
        binaries["candidate"] = args.candidate.resolve(strict=True)
    binary_hashes = {
        name: hashlib.sha256(path.read_bytes()).hexdigest()
        for name, path in binaries.items()
    }
    report = {
        "system": platform.platform(),
        "machine": platform.machine(),
        "cpus": os.cpu_count(),
        "load_before": os.getloadavg(),
        "binary_sha256": binary_hashes,
        "workload": "minimal" if args.minimal else "starter",
        "first_usable_frame_ms": None,
        "idle_frames": None,
        "first_gpu_commit_ms": None,
        "first_positive_present_ms": None,
    }
    with tempfile.TemporaryDirectory(prefix="starter-startup-") as folder:
        home = Path(folder)
        app = APP
        if args.minimal:
            from run_physical_bench import stage_minimal_app

            app = stage_minimal_app(home)
        app_hash = source_digest(app, args.minimal)
        report["minimal_sha256" if args.minimal else "starter_sha256"] = app_hash
        report["profile"], work = run_pairs(
            binaries,
            args.profiles,
            lambda binary: sample(binary, app, home, True, args.minimal),
        )
        report["timing"], _ = run_pairs(
            binaries,
            args.pairs,
            lambda binary: sample(binary, app, home, False, args.minimal),
            work,
        )
        if source_digest(app, args.minimal) != app_hash:
            raise ValueError("app sources changed during the run")
    for name, path in binaries.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != binary_hashes[name]:
            raise ValueError(f"{name} binary changed during the run")
    report["work"] = work
    report["load_after"] = os.getloadavg()
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
