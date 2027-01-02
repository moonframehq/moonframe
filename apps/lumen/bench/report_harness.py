"""Verify and summarize the headless journal without the external evaluator."""

import gzip
import json
from math import ceil
from pathlib import Path
from statistics import median
import sys


def report(records):
    if not records or not records[0]["samples"]:
        raise ValueError("empty journal")
    agents = list(dict.fromkeys(row["app"] for row in records))
    rounds, remainder = divmod(len(records), len(agents))
    settings = {(row["pace_ms"], "native" if row.get("transport") == "native" else row["helper_sha256_prefix"])
                for row in records}
    if remainder or len(settings) != 1:
        raise ValueError("partial round or mixed settings")
    reads = {s.get("reads", 0) for row in records for s in row["samples"]}
    if len(reads) != 1 or not reads <= {0, 1}:
        raise ValueError("mixed or invalid tool workloads")
    turns = len(records[0]["samples"])
    for i, row in enumerate(records):
        n, pos = divmod(i, len(agents))
        if row["round"] != n or row["app"] != agents[(pos + n) % len(agents)]:
            raise ValueError("missing session or invalid rotation")
        if row["resources"]["swapped"] is not False or len(row["samples"]) != turns:
            raise ValueError("swapped or incomplete session")
        for j, sample in enumerate(row["samples"], 1):
            if sample["turn"] != j or not (0 < sample["request_ms"] <= sample["send_ms"]
                                           <= sample["first_ms"] <= sample["idle_ms"]):
                raise ValueError("invalid turn or timestamp")
            if j in (1, 10, 50, turns) and not sample["pss_mib"] > 0:
                raise ValueError("missing memory measurement")
            if row["pace_ms"] and sample["server_span_us"] < 11_000 * row["pace_ms"]:
                raise ValueError("paced reply finished before the scheduled last word")
    print(f'{rounds} round(s) × {len(agents)} apps × {turns} turns, {records[0]["pace_ms"]} ms pacing')
    if reads == {1}:
        print(f"{len(records)*turns} verified file reads")
    if records[0]["pace_ms"]:
        count = sum(s["first_ms"] < s["send_ms"] + 11 * r["pace_ms"]
                    for r in records for s in r["samples"])
        print(f"{count}/{len(records)*turns} replies showed first text before the last word was due")
    print("app       request   first    idle p95idle session   PSS1 PSSend growth   server%")
    for app in agents:
        rows = [r for r in records if r["app"] == app]
        if len({r["binary_sha256_prefix"] for r in rows}) != 1:
            raise ValueError("mixed agent versions")
        sessions = [row["samples"] for row in rows]
        samples = [s for chat in sessions for s in chat]
        idle = sorted(s["idle_ms"] for s in samples)
        print(f"{app:9s}",
              *(f"{median(s[k] for s in samples):7.3f}" for k in ("request_ms", "first_ms", "idle_ms")),
              f"{idle[ceil(.95 * len(idle)) - 1]:7.3f}",
              f"{median(sum(s['idle_ms'] for s in chat) for chat in sessions):7.1f}",
              *(f"{median(c[j]['pss_mib'] for c in sessions):6.2f}" for j in (0, -1)),
              f"{median(c[-1]['pss_mib'] - c[0]['pss_mib'] for c in sessions):6.2f}",
              f"{median(s['server_first_us'] / (10*s['idle_ms']) for s in samples):8.2f}")


if __name__ == "__main__":
    path = Path(sys.argv[1])
    with (gzip.open if path.suffix == ".gz" else open)(path, "rt") as source:
        report([json.loads(line) for line in source])
