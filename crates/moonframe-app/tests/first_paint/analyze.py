"""Check gated screenshots and print latencies from completed private runs."""
import json
import math
from pathlib import Path
from statistics import median
import sys


def screenshot(folder, name):
    path = folder / f"{name}.png"
    if not path.is_file() or not path.stat().st_size:
        raise ValueError(f"missing or empty screenshot {path.name}")


def verify(folder):
    result = json.loads((folder / "timings.json").read_text())
    # The original SSE-only format didn't record transport or call IDs.
    transport = result.get("transport", "sse")
    if transport not in {"sse", "websocket"}:
        raise ValueError("unknown transport")
    if result.get("complete") is not True:
        raise ValueError("incomplete run")
    samples = result["samples"]
    pairs = sum(s["phase"] == "before_tool" for s in samples)
    if not pairs:
        raise ValueError("missing before_tool proof")
    phases = ["before_tool", "after_tool"] * pairs + ["cancel", "visible_control"]
    if [s["phase"] for s in samples] != phases:
        raise ValueError("incomplete or out-of-order gates")
    previous = 0
    for i, s in enumerate(samples):
        if not (previous < s["sent_ns"] <= s["capture_start_ns"] <= s["captured_ns"]
                < s["confirmed_ns"] <= s["gate_open_ns"]):
            raise ValueError(f"invalid timestamp order at gate {i + 1}")
        if s["first_ms"] != round((s["captured_ns"] - s["sent_ns"]) / 1e6, 3):
            raise ValueError(f"invalid latency at gate {i + 1}")
        previous = s["gate_open_ns"]
        screenshot(folder, s["marker"])
        if s["phase"] == "after_tool":
            number = i // 2 + 1
            screenshot(folder, f"permission-{number}")
            if "transport" in result and s.get("verified_tool_call") != f"paint-{number}":
                raise ValueError(f"unverified tool call {number}")

    checks = {s["phase"]: s for s in result["checks"]}
    if len(checks) != len(result["checks"]):
        raise ValueError("duplicate check")
    close = checks.get("cancel", {}).get("close_ms", 0)
    if not math.isfinite(close) or close <= 0:
        raise ValueError("missing or invalid cancellation")
    if checks.get("unmapped_stream", {}).get("present_attempts") != 0:
        raise ValueError("missing unmapped evidence or drew while unmapped")
    for name in ["cancelled", "remapped"]:
        screenshot(folder, name)

    print(result["app"], transport, folder)
    for kind in ["before_tool", "after_tool"]:
        values = [s["first_ms"] for s in samples if s["phase"] == kind]
        print(kind, values, "median", round(median(values), 2))
    for sample in checks.values():
        print(sample)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit("Usage: analyze.py EVIDENCE_DIRECTORY ...")
    for directory in sys.argv[1:]:
        try:
            verify(Path(directory))
        except (OSError, ValueError, KeyError, TypeError) as error:
            sys.exit(f"{directory}: {error}")
