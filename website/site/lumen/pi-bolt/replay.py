#!/usr/bin/env python3
"""Verify the Pi-Bolt comparison offline, or repeat it in a private Linux VM."""
import argparse
import csv
import hashlib
import itertools
import json
import math
from pathlib import Path
import random
import socket
from statistics import median
from types import SimpleNamespace
from zipfile import ZipFile

AGENTS = ("lumen", "pi", "pi-bolt")
TASKS = ("stream", "cancel", "tool", "resume")
METRICS = ("startup_ms", "elapsed_ms", "total_ms", "cpu_ms", "idle_mib", "peak_mib",
           "warm_ms", "prompt_bytes", "write_bytes")
FIELDS = ("storage", "run", "position", "agent", "binary", "helper", *METRICS)
PI_HASHES = {
    "pi": "2d007aff676b071f630ec3e4f9aa8a2cff265a284cc83eac3a421e041bac6dbe",
    "pi-bolt": "2174492f6b98babf8f7aedc66c597835affd0f43dc9362d0129288fcf195eeea",
}
PUBLISHED_HASHES = {**PI_HASHES, "lumen": "c5b55f0901ea8c802541f678413cf125434707e7c7c4706dace4cefe2c04bae5"}


def schedule():
    rng = random.Random(377)
    for block in range(2):
        orders = list(itertools.permutations(AGENTS))
        rng.shuffle(orders)
        for n, order in enumerate(orders, 1):
            number = block * len(orders) + n
            modes = ("tmpfs", "disk") if number % 2 else ("disk", "tmpfs")
            for mode in modes:
                for pos, agent in enumerate(order, 1):
                    yield mode, number, pos, agent


def checked(row, agent, task):
    if (row["agent"], row["task"], row["status"], row["wire"]) != (agent, task, "pass", "responses"):
        raise ValueError(f"Failed or unexpected {agent} {task} trial")
    if task != "long":
        return
    samples = row["samples"]
    if (len(samples) != 100 or row["turns"] != 100 or row["requests"] != 100
            or any(not 0 <= s["first_ms"] <= s["elapsed_ms"] or s["request_bytes"] <= 0 for s in samples)
            or row["tool_calls"] != 0 or row["output_bytes"] != 92384
            or row["fixture_tokens"]["total"] != 12000 or row["resources"]["swapped"] is not False
            or sum(s["request_bytes"] for s in samples) != row["prompt_bytes"]
            or round(sum(s["elapsed_ms"] for s in samples), 3) != row["elapsed_ms"]):
        raise ValueError(f"Incomplete or inconsistent {agent} chat")


def measurements(trials):
    for trial, expected in zip(trials, schedule(), strict=True):
        if tuple(trial[k] for k in FIELDS[:4]) != expected:
            raise ValueError(f"Expected trial {expected}")
        checked(trial, expected[-1], "long")
        row = dict(trial, **trial["resources"])
        row["warm_ms"] = median(s["elapsed_ms"] for s in row["samples"][1:])
        if (any(not math.isfinite(row[k]) or row[k] < 0 for k in METRICS)
                or round(row["startup_ms"] + row["elapsed_ms"], 3) != row["total_ms"]):
            raise ValueError(f"Invalid measurement at {expected}")
        yield {key: row[key] for key in FIELDS}


def verify(folder):
    with ZipFile(folder / "observations.zip") as archive:
        remaining = set(archive.namelist()) - {"SHA256SUMS"}
        for line in archive.read("SHA256SUMS").decode().splitlines():
            digest, name = line.split()
            remaining.remove(name)
            if hashlib.sha256(archive.read(name)).hexdigest() != digest:
                raise ValueError(f"Checksum mismatch for {name}")
        if remaining:
            raise ValueError(f"Missing checksums for {remaining}")

        def records(name):
            with archive.open(name + ".jsonl") as stream:
                for line in stream:
                    record = json.loads(line)
                    if name != "control" and (record["helper"] != PUBLISHED_HASHES["lumen"]
                                              or record["binary"] != PUBLISHED_HASHES[record["agent"]]):
                        raise ValueError(f"Unexpected binary in {name}")
                    yield record

        rows = []
        for batch in (1, 2):
            trials = measurements(records(f"batch-{batch}/benchmark"))
            rows.extend(dict(batch=batch, **row) for row in trials)
            pairs = itertools.product(TASKS, AGENTS)
            for row, (task, agent) in zip(records(f"batch-{batch}/evals"), pairs, strict=True):
                checked(row, agent, task)
        controls = itertools.product(range(3), ("lumen", "pi-bolt", "pi"), (False, True))
        for row, (n, agent, ram) in zip(records("control"), controls, strict=True):
            checked(row, agent, "long")
            if row["round"] != n or row["ram"] is not ram:
                raise ValueError("Unexpected storage control")
            print(agent, "session in RAM" if ram else "on disk", row["resources"]["write_bytes"], "bytes")
        totals = {}
        for write in csv.DictReader(archive.read("writes.csv").decode().splitlines()):
            key = write["agent"], write["file"]
            totals[key] = totals.get(key, 0) + int(write["bytes"])
        print("Session write payloads", totals)
    with (folder / "runs.csv").open(newline="") as stream:
        for actual, expected in zip(csv.DictReader(stream), rows, strict=True):
            if actual != {k: str(v) for k, v in expected.items()}:
                raise ValueError(f"CSV differs from {expected['agent']} run {expected['run']}")
    return rows


def repeat(directory, output):
    from harness_eval import isolation

    if [name for _, name in socket.if_nameindex()] != ["lo"]:
        raise ValueError("Run inside a loopback-only network namespace")
    if any((Path(path) / name).exists() for path in ("/usr/bin", "/bin", "/usr/local/bin")
           for name in ("pi", "pi-bolt")):
        raise ValueError("Remove system Pi programs from the disposable VM to prevent fallback")
    binaries = {a: directory / ("sheprd-acp" if a == "lumen" else a) for a in AGENTS}
    hashes = {}
    for name, path in binaries.items():
        with path.open("rb") as binary:
            hashes[name] = hashlib.file_digest(binary, "sha256").hexdigest()
    for agent, digest in PI_HASHES.items():
        if hashes[agent] != digest:
            raise ValueError(f"Expected the published Linux x64 binary for {agent}")
    output.mkdir(mode=0o700)

    def run(stream, task, storage, number, position, agent):
        options = SimpleNamespace(live=False, openai_fixture=True, timeout=35, model=None,
                                  allow_task_files=False, reasoning=None, live_env=False,
                                  live_home=False, disk=storage == "disk")
        mounts = [(binaries["lumen"], "/bench/bin/sheprd-acp")]
        if agent != "lumen":
            # Only one Pi executable is visible to the same RPC bridge.
            mounts.append((binaries[agent], "/bench/bin/" + agent))
        row = isolation.attempt(options, "lumen" if agent == "lumen" else "pi", task, mounts)
        row.update(agent=agent, task=task, run=number, position=position, storage=storage,
                   binary=hashes[agent], helper=hashes["lumen"])
        if row["status"] == "pass":
            row["total_ms"] = round(row["startup_ms"] + row["elapsed_ms"] + row.get("resume_ms", 0), 3)
        print(json.dumps(row, allow_nan=False), file=stream, flush=True)
        print(task, number, storage, agent, row["status"], flush=True)
        checked(row, agent, task)
        return row

    with (output / "evals.jsonl").open("x") as stream:
        for task in TASKS:
            for pos, agent in enumerate(AGENTS, 1):
                run(stream, task, "tmpfs", 1, pos, agent)
    with (output / "benchmark.jsonl").open("x") as stream:
        rows = list(measurements(run(stream, "long", *item) for item in schedule()))
    with (output / "runs.csv").open("x", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=FIELDS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", nargs=2, type=Path, metavar=("BIN_DIR", "NEW_OUTPUT_DIR"))
    args = parser.parse_args()
    rows = repeat(args.run[0].resolve(), args.run[1]) if args.run else verify(Path(__file__).parent)
    print("storage agent", *METRICS)
    for storage, agent in itertools.product(("tmpfs", "disk"), AGENTS):
        group = [r for r in rows if r["storage"] == storage and r["agent"] == agent]
        print(storage, agent, *(round(median(r[k] for r in group), 4) for k in METRICS))
