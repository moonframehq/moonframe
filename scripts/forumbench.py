#!/usr/bin/env python3
"""What the Forum plugin's page costs: `just forumbench [--before CHECKOUT]`.

Gives the page 400 posts of 40 speakers, the most it keeps of routine ones, and
moves its cursor up and down, with no window. Reads from the perf log how long
each key took: the update, and the view after it with the lines it shows, not
painting them. `--before` times the plugin of another checkout too, the two in
turns, with the same binary.
"""

import argparse
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from viewbench import COLOR, MESSAGE, REPO, micros  # noqa: E402

BENCH = """
return {
	["moves through a full forum"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send("shell", { activity = "forum" })
		local posts: { any }, voices: { [string]: any } = {}, {}
		for n = 1, 400 do
			local by = n % 40 + 1
			table.insert(posts, { n = n, at = 1000 + n * 60, by = `window-{by}`, agent = "claude", title = `Chat {by}`, kind = "did", text = `Step {n} of the work is done. The rest is told here.`, thread = n % 20 + 1 })
			voices[`|window-{by}|`] = { n = by, agent = "claude", nth = by }
		end
		local threads: { any } = {}
		for n = 1, 20 do
			table.insert(threads, { n = n, title = `Thread {n}`, followers = {} })
		end
		app.send("forum#shown", { posts = posts, threads = threads, voices = voices, old = 0 })
		for index = 1, 100 do
			app.send("forum#shown", if index % 20 < 10 then "next" else "previous")
		end
	end,
}
"""


def timed(binary, checkout):
    """Microseconds of each key, its update and views."""
    with tempfile.TemporaryDirectory() as home:
        home = Path(home)
        plugin = home / "forum"
        shutil.copytree(checkout / "examples/plugins/forum", plugin)
        shutil.rmtree(plugin / "tests")
        (plugin / "tests").mkdir()
        (plugin / "tests/bench.luau").write_text(BENCH)
        env = {
            **os.environ,
            "XDG_STATE_HOME": str(home / "state"),
            "XDG_CACHE_HOME": str(home / "cache"),
            "RUST_LOG": "moonframe::perf=debug",
        }
        base = [binary, "--user", str(home / "user")]
        subprocess.run([*base, "app", "link", str(REPO / "apps/simple"), "--yes"], env=env, check=True, capture_output=True)
        run = subprocess.run([*base, "mod", "test", str(plugin)], env=env, capture_output=True, text=True)
        log = COLOR.sub("", run.stdout + run.stderr)
        if run.returncode != 0:
            sys.exit(log[-2000:])
    found = [MESSAGE.search(line) for line in log.splitlines()]
    keys = [micros(one[2]) + micros(one[4]) for one in found if one and one[1] == "forum#shown"]
    # The posts come first, then the 100 keys.
    if len(keys) < 100:
        sys.exit(f"Only {len(keys)} of the 100 keys are in the log")
    return keys[-100:]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--before", type=Path, help="another checkout, to compare with")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--binary", default=str(REPO / "target/release/moonframe"))
    args = parser.parse_args()
    checkouts = {"now": REPO}
    if args.before:
        checkouts = {"before": args.before.resolve(), "now": REPO}
    times = {name: [] for name in checkouts}
    for _ in range(args.runs):
        for name, checkout in checkouts.items():
            times[name] += timed(args.binary, checkout)
    for name, all_times in times.items():
        print(f"{name}: median {statistics.median(all_times) / 1000:.2f} ms, least {min(all_times) / 1000:.2f} ms a key, of {len(all_times)}")


if __name__ == "__main__":
    main()
