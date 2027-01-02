"""Time keys in live chat beside an empty and a full side pane on Linux."""
import argparse
import json
import math
import os
from pathlib import Path
import statistics
import string
import tempfile

from compare import LM, Terminal, profile
from test_session import answer, event, fixture

# Moonkit asks for more when a very short answer follows several tools.
ANSWER = "Every section of the pane is filled with the most rows it accepts. " * 3 + "ENDING"


def panels(count):
    """One reply that fills every section with the most rows it accepts."""
    rows = [dict(kind="item", text=f"row {i} " + "wide 界 text " * 15, detail="d" * 200)
            for i in range(24)]
    items = [dict(id=f"fc_{i}", type="function_call", name="panel", call_id=f"call_{i}",
                  status="completed",
                  arguments=json.dumps(dict(id=str(i), title=f"Section {i}", rows=rows)))
             for i in range(count)]
    return (b"".join(event("response.output_item.done", output_index=i, item=item)
                     for i, item in enumerate(items))
            + event("response.completed", response=dict(status="completed", output=items)))


def filter_keys(term):
    # Keep every ID matched so each keystroke filters the whole catalog.
    keys = []
    for _ in range(50):
        keys.extend(term.type_key(char) for char in "abcdef")
        os.write(term.fd, b"\x15")  # Ctrl+U
        term.read(b"Filter")
    return keys


def measure(binary, full, mode):
    batches = [panels(8), answer(ANSWER)] if full else [answer(ANSWER)]
    models = [f"abcdef-{i:04}" for i in range(1000)] if mode == "picker" else None
    with tempfile.TemporaryDirectory() as root, fixture(*batches, models=models) as (server, url, requests):
        _, env = profile("lm", root)
        env.update(OPENAI_BASE_URL=url, OPENAI_MODEL="gpt-5.4")
        term = Terminal([str(binary.resolve()), "--chat"], env)
        try:
            term.read(b"Ask L")
            os.write(term.fd, b"go\r")
            for _ in batches:
                server.handle_request()
            term.read(b"ENDING")
            if mode == "picker":
                os.write(term.fd, b"\x0b")  # Ctrl+K
                server.handle_request()
                term.read(b"abcdef-0000")
            if mode == "multiline":
                # Leave room for every measured keystroke under the 64 KiB limit.
                paste = b"\x1b[200~" + b"line\t1234\r\n" * 5700 + b"PASTE_READY\x1b[201~"
                while paste:
                    paste = paste[os.write(term.fd, paste):]
                term.read(b"PASTE_READY")
            term.read(timeout=.2)
            if term.read(timeout=.5):
                raise RuntimeError("an idle pane drew frames")
            # Distinct neighbours, so each key changes a cell.
            if mode == "picker":
                keys = filter_keys(term)
            else:
                keys = [term.type_key(c) for c in (string.ascii_lowercase * 12)[:300]]
            return keys, term.memory(), len(json.dumps(requests[0].get("tools", [])))
        finally:
            term.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--multiline", dest="mode", action="store_const", const="multiline",
                       help="type after a 61 KiB bracketed paste")
    modes.add_argument("--picker", dest="mode", action="store_const", const="picker",
                       help="filter a 1,000-model catalog")
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("binaries", nargs="*", type=Path, default=[LM])
    args = parser.parse_args()
    results = {}
    for _ in range(args.rounds):
        for binary in args.binaries:
            for full in (False, True):
                results.setdefault((binary, full), []).append(measure(binary, full, args.mode))
    for (binary, full), runs in results.items():
        keys = sorted(key for run in runs for key in run[0])
        print(f"{binary} {'full' if full else 'empty'} pane:",
              f"key median {statistics.median(keys):.3f} ms,",
              f"p95 {keys[math.ceil(len(keys) * .95) - 1]:.3f} ms,",
              f"RSS {statistics.median(run[1] for run in runs):.1f} MiB,",
              f"tools {runs[0][2]} bytes")
