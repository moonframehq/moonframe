#!/usr/bin/env python3
"""Reference --llm-cmd executable demonstrating the exact JSON stdin/stdout contract.

Reads {"system": ..., "user": {"goal": ..., "diagnosis": ..., "causal": ...,
"offer": ..., "picked_action": ...}} from stdin and prints a single JSON
decision {"action": ..., "change": ..., "summary": ...} to stdout.

Swap the body with a local model (e.g. `ollama run ...`) or external CLI
while preserving the exact zero-knowledge public input boundary.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from agent import decide_heuristic  # noqa: E402


def main() -> int:
    prompt = json.load(sys.stdin)
    user = prompt["user"]
    decision = decide_heuristic(
        {
            "diagnosis": user["diagnosis"],
            "causal": user.get("causal"),
            "offer": user.get("offer"),
            "goal": user.get("goal", ""),
        },
        user.get("goal", ""),
    )
    print(json.dumps(decision))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
