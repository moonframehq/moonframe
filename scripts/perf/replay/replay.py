"""Record or replay synthetic inbox events, or compare two saved runs offline."""

import argparse
import json
import math
from pathlib import Path
import statistics
import subprocess
import sys

FORMAT = "moonframe-inbox-v1"


def scenario():
    def scroll(start):
        return {"kind": "scroll", "start": start}

    return [
        {"kind": "update", "edit": 3, "shift": 0},
        scroll(0),
        {"kind": "click", "id": 3},
        *map(scroll, range(1, 6)),
        {"kind": "click", "id": 9},
        {"kind": "update", "edit": 9, "shift": 1},
        {"kind": "click", "id": 10},
        {"kind": "update", "edit": 11, "shift": 1},
        {"kind": "update", "edit": 9000, "shift": 1},
        scroll(4), scroll(3), scroll(9984), scroll(9996),
        {"kind": "click", "id": 0},
        scroll(0),
        {"kind": "update", "edit": 0, "shift": 0},
        {"kind": "click", "id": 3},
    ]


def check_output(expected, actual, index, event):
    if expected != actual:
        field = next(k for k in sorted(expected.keys() | actual.keys())
                     if k not in expected or k not in actual or expected[k] != actual[k])
        left, right = expected.get(field), actual.get(field)
        if field == "tree" and isinstance(left, str) and isinstance(right, str):
            a, b = left.split("\n"), right.split("\n")
            i = next((i for i, pair in enumerate(zip(a, b)) if pair[0] != pair[1]),
                     min(len(a), len(b)))
            left, right = a[i:i+1], b[i:i+1]
        raise ValueError(f"behavior changed at event {index} {event}, {field}: "
                         f"{left!r} -> {right!r}")


def run(worker, events, reuse, repeat, reference=None):
    request = json.dumps({"events": events, "reuse": reuse})
    if repeat < 1:
        raise ValueError("repeat must be positive")
    samples = []
    for _ in range(repeat):
        result = subprocess.run([worker], input=request, text=True, capture_output=True)
        if result.returncode:
            raise ValueError(f"worker failed ({result.returncode}) {result.stderr.strip()}")
        steps = [json.loads(line) for line in result.stdout.splitlines()]
        if len(steps) != len(events):
            raise ValueError("worker returned incomplete trace")
        outputs = [step.pop("output") for step in steps]
        if reference is None:
            reference = outputs
        for i, event in enumerate(events):
            check_output(reference[i], outputs[i], i, event)
        samples.append(steps)
    return dict(format=FORMAT, reuse=reuse, events=events, outputs=outputs, samples=samples)


def load(path):
    report = json.loads(path.read_text(encoding="utf-8"))
    if report["format"] != FORMAT or not report["samples"]:
        raise ValueError("unknown or empty report")
    events = report["events"]
    if not events or len(report["outputs"]) != len(events):
        raise ValueError("missing expected output")
    if type(report["reuse"]) is not bool:
        raise ValueError("invalid reuse mode")
    for output in report["outputs"]:
        if (not isinstance(output["tree"], str) or not output["tree"]
                or not isinstance(output["selected"], str)
                or any(type(output[k]) is not int for k in ("count", "start", "clicks"))):
            raise ValueError("invalid expected output")
    for event in events:
        keys = {"scroll": {"start"}, "update": {"edit", "shift"}, "click": {"id"}}[event["kind"]]
        if event.keys() != keys | {"kind"} or any(
                type(event[k]) is not int or not 0 <= event[k] < 10000 for k in keys):
            raise ValueError(f"invalid event {event}")
    for sample in report["samples"]:
        if len(sample) != len(events):
            raise ValueError("incomplete sample")
        for step in sample:
            for value in (step["ns"], step["work"]["reads"], step["work"]["views"]):
                if type(value) is not int or value < 0:
                    raise ValueError("invalid measurement")
    return report


def summary(report):
    groups = {}
    for sample in report["samples"]:
        for event, step in zip(report["events"], sample):
            groups.setdefault(event["kind"], []).append(step)
    stats = {}
    for kind, steps in groups.items():
        times = sorted(step["ns"] for step in steps)
        stats[kind] = {
            "median_us": statistics.median(times) / 1000,
            "p95_us": times[math.ceil(len(times) * .95) - 1] / 1000,
            **{key: statistics.mean(step["work"][key] for step in steps)
               for key in ("reads", "views")},
        }
    return stats


def compare(before, after):
    if before["events"] != after["events"]:
        raise ValueError("cannot compare different event sequences")
    for i, event in enumerate(before["events"]):
        check_output(before["outputs"][i], after["outputs"][i], i, event)
    a, b = summary(before), summary(after)
    delta = {k: {m: b[k][m] - v for m, v in row.items()} for k, row in a.items()}
    return {"equivalent": True, "before": a, "after": b, "delta": delta}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", action="store_true", help="print machine-readable summary")
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("record", "replay", "compare"):
        cmd = commands.add_parser(name)
        if name != "record":
            cmd.add_argument("baseline", type=Path)
        if name == "compare":
            cmd.add_argument("candidate", type=Path)
        else:
            cmd.add_argument("output", type=Path)
            cmd.add_argument("--worker", type=Path, required=True)
            cmd.add_argument("--repeat", type=int, default=5)
            cmd.add_argument("--reuse", action=argparse.BooleanOptionalAction)
    args = parser.parse_args()
    try:
        base = load(args.baseline) if args.command != "record" else None
        if args.command == "compare":
            result = compare(base, load(args.candidate))
        else:
            if base and args.output.resolve() == args.baseline.resolve():
                raise ValueError("keep baseline and output separate")
            reuse = args.reuse if args.reuse is not None else bool(base and base["reuse"])
            report = run(args.worker.resolve(), base["events"] if base else scenario(),
                         reuse, args.repeat, base["outputs"] if base else None)
            result = compare(base, report) if base else {"recorded": summary(report)}
            args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        if args.json:
            print(json.dumps({"error": str(error)}))
        else:
            print(error, file=sys.stderr)
        return 1
    if args.json:
        print(json.dumps(result))
    else:
        if result.get("equivalent"):
            print("Equivalent rendered output and state")
        print("event    run         median_us     p95_us  reads/event  views/event")
        for kind in result.get("recorded", result.get("before")):
            for label, stats in result.items():
                if isinstance(stats, dict):
                    row = stats[kind]
                    print(f"{kind:8} {label:10} {row['median_us']:10.2f} {row['p95_us']:10.2f}"
                          f" {row['reads']:12.2f} {row['views']:12.2f}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
