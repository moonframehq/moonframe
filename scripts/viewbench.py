#!/usr/bin/env python3
"""What an app's Luau views cost: `just viewbench APP [--seed DIR] [--runs N]`.

Opens an example app (or `app`, the starter) several times, each with folders
and a home of its own, lets it start and settle, and reads its perf log at
`debug`: for every message a mod got, how long its update took and how long
the whole message took (the update and every view that ran after it, of any
mod); for every provider publication, how long the views it woke took; and
how long each frame took to build. Prints medians and minimums of those whole
times, never divided per view, so a change to a mod can state before and
after numbers: run it on both versions back to back on the same machine. `--seed DIR` copies DIR into each run's home first
(say, a vault as `Commonplace/` for Commonplace). The window must be on screen
for frames to build (`--foreground`, or a VM); views run either way.
"""

import argparse
import json
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import tabbench  # noqa: E402

REPO = tabbench.REPO
COLOR = re.compile(r"\x1b\[[0-9;]*m")
MESSAGE = re.compile(r"message to (\S+): updated in (\S+), (\d+) views ran in (\S+)")
PUBLISHED = re.compile(r"provider (\S+): published, (\d+) views ran in (\S+)")
FRAME = re.compile(r"frame: built in (\S+)")


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("app", help="an example's name, or `app` for the starter")
    parser.add_argument("--seed", help="a folder copied into each run's home before it starts")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--seconds", type=float, default=8, help="seconds each run lasts")
    parser.add_argument("--binary", default=str(REPO / "target/release/moonframe"))
    parser.add_argument("--foreground", action="store_true")
    parser.add_argument("--out", help="folder for the logs and views.json (default: a new one in /tmp)")
    return parser.parse_args()


def micros(text):
    """`412.5µs`, `1.3ms` or `2.1s` as microseconds."""
    found = re.match(r"([\d.]+)(ns|µs|us|ms|s)$", text)
    if not found:
        return None
    value, unit = float(found.group(1)), found.group(2)
    return value * {"ns": 0.001, "µs": 1, "us": 1, "ms": 1000, "s": 1_000_000}[unit]


def run_once(args, out, index):
    """One launch; returns the log's path. Every run gets a folder of its
    own, made new in `out`: nothing there is ever deleted."""
    folder = Path(tempfile.mkdtemp(prefix=f"{args.app}-{index}-", dir=out))
    root = folder / "run"
    env = tabbench.isolated_env(root)
    home = root / "home"
    if args.seed:
        shutil.copytree(args.seed, home, symlinks=True)
    home.mkdir(parents=True, exist_ok=True)
    # A home of its own, so an app that opens a folder there (Commonplace's
    # ~/Commonplace) never reaches the person's.
    env["HOME"] = str(home)
    env["RUST_LOG"] = "moonframe::perf=debug,warn"
    user = root / "user"
    command = [args.binary, "--user", str(user), "--release"]
    if args.app != "app":
        tabbench.link_app(args.binary, user, env, REPO / "examples" / args.app)
        command += ["--profile", args.app]
    else:
        command.append(str(REPO / "app"))
    if not args.foreground:
        command.append("--background")
    log_path = folder / "app.log"
    with open(log_path, "w") as log:
        app = subprocess.Popen(command, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=REPO)
        try:
            time.sleep(args.seconds)
            exited = app.poll()
        finally:
            tabbench.stop(app)
            tabbench.clean_up(env, "auto")
    if exited is not None:
        # A partial log would pass for a quicker app: stop rather than mix it in.
        sys.exit(f"viewbench: run {index + 1} exited ({exited}) before it was measured; see {log_path}")
    return log_path


def read(paths):
    """Microseconds, whole: per mod, its update and the whole of each message
    it got; per provider, the views each publication woke; each frame."""
    updates, messages, published, frames = {}, {}, {}, []
    for path in paths:
        with open(path, errors="replace") as log:
            for line in log:
                line = COLOR.sub("", line)
                if found := MESSAGE.search(line):
                    update = micros(found.group(2)) or 0
                    updates.setdefault(found.group(1), []).append(update)
                    messages.setdefault(found.group(1), []).append(update + (micros(found.group(4)) or 0))
                elif found := PUBLISHED.search(line):
                    if int(found.group(2)):
                        published.setdefault(found.group(1), []).append(micros(found.group(3)) or 0)
                elif found := FRAME.search(line):
                    frames.append(micros(found.group(1)) or 0)
    return updates, messages, published, frames


def row(name, samples):
    return {"name": name, "count": len(samples), "median_us": round(statistics.median(samples)), "min_us": round(min(samples))}


def main():
    args = parse_args()
    if not Path(args.binary).exists():
        sys.exit(f"viewbench: no {args.binary}; build it with: cargo build --release -p moonframe-app")
    examples = sorted(
        path.parent.name
        for path in (REPO / "examples").glob("*/moonframe.toml")
        if "[app]" in path.read_text()
    )
    # Only names of apps here: never a path, which could reach outside.
    if args.app != "app" and args.app not in examples:
        sys.exit(f"viewbench: no example app named {args.app}; these are: {', '.join(examples)}")
    if args.seed and not Path(args.seed).is_dir():
        sys.exit(f"viewbench: --seed {args.seed} is not a folder")
    out = Path(args.out).resolve() if args.out else Path(tempfile.mkdtemp(prefix="viewbench-"))
    out.mkdir(parents=True, exist_ok=True)
    logs = []
    for index in range(args.runs):
        print(f"  run {index + 1} of {args.runs}...", file=sys.stderr, flush=True)
        logs.append(run_once(args, out, index))
    updates, messages, published, frames = read(logs)
    report = {
        "updates": [row(name, samples) for name, samples in sorted(updates.items())],
        "messages": [row(name, samples) for name, samples in sorted(messages.items())],
        "published": [row(name, samples) for name, samples in sorted(published.items())],
        "frames": row("frame", frames) if frames else None,
    }
    (out / "views.json").write_text(json.dumps(report, indent=2) + "\n")
    table = [("", "count", "median", "min")]
    kinds = (("update of", report["updates"]), ("message to", report["messages"]), ("provider", report["published"]))
    for kind, rows in kinds:
        for entry in rows:
            table.append((f"{kind} {entry['name']}", str(entry["count"]), f"{entry['median_us']}µs", f"{entry['min_us']}µs"))
    if report["frames"]:
        entry = report["frames"]
        table.append(("frame built", str(entry["count"]), f"{entry['median_us']}µs", f"{entry['min_us']}µs"))
    widths = [max(len(line[column]) for line in table) for column in range(4)]
    for index, line in enumerate(table):
        print("  ".join(cell.ljust(width) if column == 0 else cell.rjust(width) for column, (cell, width) in enumerate(zip(line, widths))))
        if index == 0:
            print("  ".join("-" * width for width in widths))
    print(f"\nWhole times over {args.runs} runs of {args.seconds:g} s: a message counts its update and every view")
    print(f"that ran after it, of any mod. Logs and views.json in {out}")


if __name__ == "__main__":
    main()
