"""Record synthetic hits once, then reproduce their checked decisions without either renderer."""

import argparse
import json
import re
import subprocess
import sys
from hashlib import sha256
from pathlib import Path

from observations import HOSTS, LOAD, UPDATE, WIDTHS, extract, need

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
RAW = HERE.parent / "raw"
OUT = RAW / "transfer-replay"
RECORD = OUT / "receipt.json"
PIN = OUT / "receipt.sha256"
LIMIT = 64 * 1024
FORMAT = "relay-synthetic-v1"
UNKNOWN = [
    "winning_style",
    "full_measurement_payload",
    "post_reload_update_message",
    "native_event_delivery",
    "presentation",
    "provider_result",
]
COMPONENTS = ("avatar", "conversation-list", "count-bubble", "kbd", "pill-tabs", "search-field")


def digest(data):
    return sha256(data).hexdigest()


def resources(root=ROOT):
    files = {
        "fixture": root / "crates/moonframe-core/examples/relay_replay.rs",
        "prelude": root / "crates/moonframe-core/src/prelude.luau",
        "style": root / "examples/relay/style.luau",
        "sidebar": root / "examples/relay/mods/sidebar/main.luau",
        **{name: root / f"app/components/{name}.luau" for name in COMPONENTS},
    }
    pins = {}
    for key, path in files.items():
        need(path.is_file(), "missing " + key)
        pins[key] = digest(path.read_bytes())
    return pins


def execute(width, path, repo):
    binary = repo / "target/debug/examples/relay_replay"
    need(binary.is_file(), "missing replay executable")
    need(type(width) is int and width in WIDTHS, "measurement")
    need(type(path) is list and 0 < len(path) <= 12
         and all(type(n) is int and 0 <= n < 64 for n in path), "stack path")
    child = subprocess.run([binary, str(width), json.dumps(path)], capture_output=True,
                           timeout=20, cwd=repo, check=False)
    need(child.returncode == 0, "isolated replay refused")
    return json.loads(child.stdout)


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False)


def normalize(draw):
    # Revision tokens are workspace-local. Prove the links before substituting
    # roles so an expired token cannot be normalized into a current one.
    ids = [draw[stage]["revision"] for stage in ("unmeasured", "pick", "loaded")]
    need(all(re.fullmatch("[0-9a-f]{16}", token) for token in ids)
         and len(set(ids)) == len(ids), "distinct revisions")
    prior, picked, loaded = ids
    need(draw["measure"]["from"] == prior and draw["measure"]["to"] == picked,
         "measurement revision")
    need(draw["preview"]["base"] == picked and draw["loaded"]["base"] == picked,
         "review revision")
    need(draw["search_probe"]["from"] == loaded, "effect revision")
    result = canonical(draw)
    for token, role in zip(ids, ("unmeasured", "picked", "loaded")):
        result = result.replace(f'"{token}"', f'"@{role}"')
    return result


def join(draw, hosts):
    expected = [(name, enabled) for name in HOSTS for enabled in (False, True)]
    need([(h["host"], h["inspection"]) for h in hosts] == expected, "missing renderer")
    for item in hosts:
        hit, preview, loaded = (item[key] for key in ("pick", "preview", "loaded"))
        need(hit["revision"] == preview["base"] == loaded["base"] != loaded["revision"],
             "host revision")
        need(hit["point"] == [70, 210] and loaded["cause"] in (LOAD, UPDATE),
             "host observation")
        need(all(preview[key] == loaded[key] for key in ("name", "time")), "geometry changed")
        need(hit["width"] == draw["measure"]["pane"] and hit["path"] == draw["pick"]["path"]
             and hit["cause"] == draw["pick"]["cause"], "host pick")
        for stage in (preview, loaded):
            # Independent observation of placement. Never evaluate the width rule here.
            x, w, h = stage["name"]
            tx, dy, _, th = stage["time"]
            inline = tx >= x + w - 1 and abs(dy + (th - h) / 2) < 3
            below = dy >= h - 1
            need(inline != below and inline == draw["loaded"]["decision"]["shown"],
                 "renderer placement")


def record(repo):
    pins = resources(repo)
    logs = {h: extract(RAW / "transfer-workflow" / (h.lower() + ".log"), h) for h in HOSTS}
    cases = []
    for width in WIDTHS:
        hosts = [logs[h][width, t] for h in HOSTS for t in ("false", "true")]
        hit = hosts[0]["pick"]
        draw = execute(hit["width"], hit["path"], repo)
        normalize(draw)
        join(draw, hosts)
        cases.append({"observed": hosts, "core": draw})
    need(pins == resources(repo), "inputs changed during recording")
    data = json.dumps({"format": FORMAT, "sources": pins, "unknown": UNKNOWN, "cases": cases},
                      sort_keys=True, indent=2, allow_nan=False).encode() + b"\n"
    need(len(data) <= LIMIT, "receipt budget")
    OUT.mkdir(exist_ok=True)
    RECORD.write_bytes(data)
    PIN.write_text(digest(data) + "\n")
    print(f"recorded {len(cases)} core journeys, {sum(len(c['observed']) for c in cases)} host hits")
    print("sha256", digest(data))


def verify(data, pin, repo=ROOT):
    need(len(data) <= LIMIT, "receipt budget")
    need(digest(data) == pin, "receipt digest")
    record = json.loads(data)
    need(record["format"] == FORMAT and record["unknown"] == UNKNOWN, "schema")
    pins = resources(repo)
    for key, value in pins.items():
        need(record["sources"].get(key) == value, "missing or changed " + key)
    need(record["sources"] == pins, "unknown input")
    need(len(record["cases"]) == len(WIDTHS), "missing control")
    for case, width in zip(record["cases"], WIDTHS):
        original = case["core"]
        expected = normalize(original)
        hit = case["observed"][0]["pick"]
        need(hit.get("width") == width, "missing or incorrect measurement")
        need("path" in hit, "missing path")
        fresh = execute(hit["width"], hit["path"], repo)
        need(fresh["pick"]["revision"] != original["pick"]["revision"], "reused draw")
        need(normalize(fresh) == expected, "decision or effect mismatch")
        join(fresh, case["observed"])
        print(width, fresh["pick"]["decision"]["parent"], "->",
              fresh["loaded"]["decision"]["parent"], "matched", len(case["observed"]), "host hits")
    need(pins == resources(repo), "inputs changed during replay")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("record", "verify"))
    parser.add_argument("--repo", type=Path, default=ROOT, help="trusted checkout with built example")
    parser.add_argument("--pin", help="independently trusted SHA-256 of receipt")
    args = parser.parse_args()
    if args.action == "record":
        record(args.repo.resolve())
    else:
        with RECORD.open("rb") as stream:
            verify(stream.read(LIMIT + 1), args.pin or PIN.read_text().strip(), args.repo.resolve())


if __name__ == "__main__":
    try:
        main()
    except ValueError as error:
        print("refused", error if type(error) is ValueError else "invalid JSON", file=sys.stderr)
        sys.exit(1)
    except (OSError, KeyError, IndexError, TypeError, RecursionError, subprocess.TimeoutExpired):
        sys.exit("refused missing or malformed input")
