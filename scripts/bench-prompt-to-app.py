"""Run Simple's gallery prompts through signed-in Codex, one fresh window each.

python3 scripts/bench-prompt-to-app.py --live --jobs 3
python3 scripts/bench-prompt-to-app.py --replay /tmp/simple-prompt-...
Add recipe IDs to run a subset. Live runs spend agent tokens. Replay opens
the saved Luau files with no providers, without sending any prompts.

The input is the gallery's own wording. This measures generation with up
to two automatic repairs. The real Simple shell prepares the
brief. The headless chat has no desktop MCP tools, shell check command or accounts.
The chat provider validates the generated window on its version worker.
An interaction means a visible change after a local input or click. Persistence
means that change survives a fresh workspace opening the same SQLite file.
This can be as small as a search query. Neither is a feature-completeness score.
Inspect initial.txt, changed.txt and reopened.txt for the actual UI.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def catalogue():
    source = (ROOT / "app/components/app-recipes.luau").read_text()
    prompts = re.findall(r'\bid = "([\w-]+)", title = "([^"]+)",\s+prompt = "([^"]+)"', source)
    recipes = {key: (title, prompt) for key, title, prompt in prompts}
    if not recipes or len(recipes) != len(prompts) or len(recipes) != source.count("prompt = "):
        raise ValueError("Could not read every recipe exactly once")
    return recipes


def binary(package):
    build = subprocess.run(
        ["cargo", "test", "--locked", "--lib", "-p", package, "--no-run", "--message-format=json-render-diagnostics"],
        cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True,
    )
    artifacts = (json.loads(line) for line in build.stdout.splitlines())
    return next(a["executable"] for a in artifacts if a.get("executable") and a["profile"]["test"])


def test(executable, case, name):
    log = case / f"{name}.log"
    with log.open("w") as output:
        subprocess.run(
            [executable, f"tests::prompt_to_app::{name}", "--exact", "--ignored", "--nocapture"],
            cwd=ROOT, env={**os.environ, "SIMPLE_CASE": str(case)},
            stdout=output, stderr=subprocess.STDOUT, check=True,
        )
    if "test result: ok. 1 passed;" not in log.read_text():
        raise RuntimeError(f"Missing test result for {case.name} in {log}")


def read(path):
    return json.loads(path.read_text()) if path.is_file() else {}


def score(case, title):
    brief = (case / "brief.txt").read_text().partition("# Related app layouts")[2]
    first = next((line for line in brief.splitlines() if line.startswith("- ")), "")
    result = read(case / "result.json")
    present = (case / "user/mods/window-1/main.luau").is_file()
    probe = read(case / "evaluation.json") if present else {}
    checks = result.get("checks", [])
    actions = probe.get("actions", [])
    action = next((a for a in actions if a.get("saved")), None)
    action = action or next((a for a in actions if a.get("changed")), {})
    return dict(
        recipe=case.name, matched=first.startswith(f"- {title} ("),
        validated=bool(checks), repairs=result.get("repairs", 0),
        first_error=checks[0] if checks else None,
        repaired=bool(checks and checks[0] and checks[-1] is None),
        file=present, ui=probe.get("ui", False),
        interaction=probe.get("changed", False), restored=probe.get("saved", False),
        control=action.get("name", ""), seconds=round(result.get("elapsed_s", 0), 2),
        first_file_s=result.get("first_s"), timeout=result.get("timed_out"),
        status=result.get("status"), error=probe.get("error", "")[:300],
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--live", action="store_true", help="send prompts to a signed-in agent")
    mode.add_argument("--replay", type=Path, help="reevaluate existing outputs offline")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("recipes", nargs="*")
    args = parser.parse_args()
    recipes = catalogue()
    chosen = list(dict.fromkeys(args.recipes or recipes))
    if args.jobs < 1 or not set(chosen) <= recipes.keys():
        parser.error("Choose a positive job count and known recipe IDs")
    root = args.replay.resolve() if args.replay else Path(tempfile.mkdtemp(prefix="simple-prompt-"))
    print(f"Results in {root}", flush=True)
    runner = binary("moonframe-chat") if args.live else None
    probe = binary("moonframe-store")

    def run(key):
        title, prompt = recipes[key]
        case = root / "cases" / key
        if runner:
            case.mkdir(parents=True)
            (case / "prompt.txt").write_text(prompt)
            test(runner, case, "prompt_to_app")
        if (case / "user/mods/window-1/main.luau").is_file():
            test(probe, case, "evaluate_generated_window")
        row = score(case, title)
        print(key, row["repairs"], "repairs", row["seconds"], "s", "UI" if row["ui"] else "no UI", row["control"], flush=True)
        return row

    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        rows = list(pool.map(run, chosen))
    with (root / "scores.csv").open("w", newline="") as output:
        writer = csv.DictWriter(output, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)
    for field in ("matched", "file", "ui", "interaction", "restored"):
        print(f"{field} {sum(r[field] for r in rows)}/{len(rows)}")
    print("Windows checked", sum(r["validated"] for r in rows))
    print("First checks with errors", sum(bool(r["first_error"]) for r in rows))
    print("Repair turns", sum(r["repairs"] for r in rows))
    print("Windows repaired", sum(r["repaired"] for r in rows))
    print("Median time per prompt", round(median(r["seconds"] for r in rows), 2), "s")


if __name__ == "__main__":
    main()
