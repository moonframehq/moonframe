"""Check gated screenshots and print latencies from completed private runs."""
from pathlib import Path
import json
import sys
from statistics import median


def verify(folder):
    result = json.loads((folder / "timings.json").read_text())
    # The original SSE-only format didn't record transport or call IDs.
    transport = result.get("transport", "sse")
    print(result["app"], transport, folder)
    assert transport in {"sse", "websocket"}
    assert result.get("complete"), "incomplete run"
    samples = result["samples"]
    pairs = sum(s["phase"] == "before_tool" for s in samples)
    assert pairs > 0, "missing before_tool proof"
    phases = ["before_tool", "after_tool"] * pairs + ["cancel", "visible_control"]
    assert [s["phase"] for s in samples] == phases, "incomplete or out-of-order gates"
    previous = 0
    for i, s in enumerate(samples):
        assert previous < s["sent_ns"] <= s["capture_start_ns"] <= s["captured_ns"]
        assert s["captured_ns"] < s["confirmed_ns"] <= s["gate_open_ns"]
        assert s["first_ms"] == round((s["captured_ns"] - s["sent_ns"]) / 1e6, 3)
        previous = s["gate_open_ns"]
        assert (folder / f"{s['marker']}.png").stat().st_size > 0
        if s["phase"] == "after_tool":
            number = i // 2 + 1
            assert (folder / f"permission-{number}.png").stat().st_size > 0
            if "transport" in result:
                assert s["verified_tool_call"] == f"paint-{number}"
    for kind in ["before_tool", "after_tool"]:
        values = [s["first_ms"] for s in samples if s["phase"] == kind]
        print(kind, values, "median", round(median(values), 2))
    checks = {s["phase"]: s for s in result["checks"]}
    for sample in checks.values():
        print(sample)
    assert checks["cancel"]["close_ms"] > 0
    assert checks["unmapped_stream"]["present_attempts"] == 0, "drew while unmapped"
    for name in ["cancelled", "remapped"]:
        assert (folder / f"{name}.png").stat().st_size > 0


if len(sys.argv) < 2:
    sys.exit("Usage: analyze.py EVIDENCE_DIRECTORY ...")
for directory in sys.argv[1:]:
    verify(Path(directory))
