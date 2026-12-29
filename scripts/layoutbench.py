#!/usr/bin/env python3
"""Simple's frames while several chats answer side by side: `just layoutbench`.

Opens Simple (apps/simple) once for each case, with folders of its own, a
layout plugin on and a scripted stand-in for the `chat` provider: `--chats`
open chats that all get a few words `--rate` times a second, and 26 more in the
list. Reads GPUI's frame statistics (`MOONFRAME_FRAME_LOG`) once it has settled
and prints each frame's main-thread time against 8.33 ms, 120 Hz. Nothing real
is started and no agent runs. Build with `--features profiler`; the window must
be on screen for frames to be drawn (`--foreground`, a VM or Xvfb).

`--app DIR` times the apps/simple, app and examples of another checkout, for a
before and an after with one build.
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import tabbench  # noqa: E402

REPO = tabbench.REPO

PEER = r'''
import json, sys, time
layout, chats, rate = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
SAID = "Some words of an answer, as an agent writes them, with `code` and **weight**. " * 6
def chat(n, step):
    rows = []
    if n <= chats:
        for row in range(40):
            kind = "user" if row % 4 == 0 else "answer"
            text = SAID[:80] if kind == "user" else SAID
            if row == 39:
                text += " and then some more" * (step % 60)
            rows.append({"type": kind, "key": f"r{row}", "text": text, "streaming": row == 39})
    return {"id": f"c{n}", "owner": "shell", "cwd": f"/x/{n}", "status": "live",
            "view": {"title": f"Chat number {n}", "status": "working" if n <= chats else "idle", "rows": rows}}
step = 0
while True:
    print(json.dumps({"available": True, "default": "claude", "agents": ["claude"],
        "interface": {"layout": layout}, "chats": [chat(n, step) for n in range(1, 31)]}), flush=True)
    step += 1
    time.sleep(1 / rate)
'''

# Opens the chats one after the other, as a sidebar would.
OPENER = """return mod {
	region = "none",
	subscribe = { "simple/chats" },
	update = function(state, msg)
		local heard = msg.value and msg.value.heard or 0
		if msg.topic == "simple/chats" and heard < %d then
			return state, {
				{ to = "topic:simple/open", msg = { n = heard + 1, chat = `c{heard + 1}`, window = 0 } },
				{ to = "app:grow", msg = { width = %d, height = 900 } },
			}
		end
		return state
	end,
	view = function() return ui.row {} end,
}
"""


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", default=str(REPO / "target/release/moonframe"))
    parser.add_argument("--app", type=Path, default=REPO, help="the checkout whose Simple to time (default: this one)")
    parser.add_argument("--case", action="append", help="LAYOUT:CHATS, such as beside:3; more than one may be given")
    parser.add_argument("--rate", type=float, default=30, help="how often each chat gets a few words, a second")
    parser.add_argument("--seconds", type=float, default=6, help="how long each case is timed")
    parser.add_argument("--width", type=int, default=1560, help="how wide the window is")
    parser.add_argument("--settle", type=float, default=5, help="how long it has to start and open the chats")
    parser.add_argument("--foreground", action="store_true", help="bring the window forward")
    parser.add_argument("--shot", help="a command run once each case is timed, with its name added")
    return parser.parse_args()


def main_thread_ms(pid):
    """The processor time of the app's main thread so far, without what it
    waited for one: on a busy machine the frames' times count that too."""
    try:
        return int(Path(f"/proc/{pid}/task/{pid}/schedstat").read_text().split()[0]) / 1e6
    except (OSError, ValueError, IndexError):
        return None


def run(args, layout, chats, out):
    root = out / "run"
    env = tabbench.isolated_env(root)
    env["HOME"] = str(root / "home")
    (root / "home").mkdir(parents=True)
    user = root / "user"
    tabbench.link_app(args.binary, user, env, args.app / "apps/simple")
    profile = user / "profiles/simple"
    provider = profile / "providers/chat"
    provider.mkdir(parents=True)
    (provider / "peer.py").write_text(PEER)
    command = [sys.executable, "peer.py", layout, str(chats), str(args.rate)]
    (provider / "provider.toml").write_text(f'command = {json.dumps(command)}\nkind = "process"\n')
    opener = profile / "mods/opener"
    opener.mkdir(parents=True)
    (opener / "main.luau").write_text(OPENER % (chats, args.width))
    plugin = args.app / "examples/plugins" / layout
    if plugin.exists():
        # As one of the user's own, which needs no question answered.
        (profile / "mods" / layout).symlink_to(plugin / "mods" / layout)
    frames_path = out / "frames.jsonl"
    env["MOONFRAME_FRAME_LOG"] = str(frames_path)
    command = [args.binary, "--user", str(user), "--profile", "simple", "--release", str(args.app / "app")]
    if not args.foreground:
        command.append("--background")
    with open(out / "app.log", "w") as log:
        app = subprocess.Popen(command, env=env, stdout=log, stderr=subprocess.STDOUT, cwd=REPO)
        try:
            time.sleep(args.settle)
            start = time.time() * 1000
            main_start = main_thread_ms(app.pid)
            time.sleep(args.seconds)
            end = time.time() * 1000
            main_end = main_thread_ms(app.pid)
            if args.shot:
                subprocess.run([*args.shot.split(), f"{layout}-{chats}"], check=False)
            time.sleep(0.5)
            if app.poll() is not None:
                sys.exit(f"layoutbench: the app exited early; see {out / 'app.log'}")
        finally:
            tabbench.stop(app)
    span = tabbench.bounds(tabbench.read_lines(frames_path), start, end)
    if span is None:
        sys.exit("layoutbench: no frames: is the window on screen, and the build one with --features profiler?")
    first, last = span
    work = tabbench.subtract(tabbench.merged_refresh(last, "work"), tabbench.merged_refresh(first, "work"))
    shown = tabbench.subtract(last["dirty_to_present"], first["dirty_to_present"])
    frames = sum(count for _, count in work)
    took, waited = tabbench.quantiles(work), tabbench.quantiles(shown)
    late = 100 * tabbench.over(work, tabbench.FRAME_120HZ_NS) / max(frames, 1)
    seconds = (last["unix_ms"] - first["unix_ms"]) / 1000
    each = "-"
    if main_start is not None and main_end is not None:
        each = f"{(main_end - main_start) / (frames / seconds * args.seconds):.2f}"
    print(
        f"{layout:>8} {chats:>5} {frames / seconds:>6.1f} {late:>9.1f}% "
        f"{took['p50']}/{took['p95']}/{took['p99']}".ljust(56)
        + f"{waited['p50']}/{waited['p95']}/{waited['p99']}".ljust(22)
        + each,
        flush=True,
    )


def main():
    args = parse_args()
    if not Path(args.binary).exists():
        sys.exit(f"layoutbench: no {args.binary}; build it with: cargo build --release -p moonframe-app --features profiler")
    args.app = args.app.resolve()
    out = Path(tempfile.mkdtemp(prefix="layoutbench-"))
    print(f"load {os.getloadavg()[0]:.1f} on {os.cpu_count()} cores; logs in {out}")
    print("  layout chats    fps  over 8.33  work p50/p95/p99 ms   shown p50/p95/p99 ms  main-thread CPU ms/frame")
    for case in args.case or ["single:1", "beside:2", "beside:3", "beside:4", "stacked:4"]:
        layout, _, chats = case.partition(":")
        folder = out / case.replace(":", "-")
        folder.mkdir()
        run(args, layout, int(chats), folder)


if __name__ == "__main__":
    main()
