#!/usr/bin/env python3
"""Runs the feature-screencast skill's recorder for this film:

  film.py SKILL_DIR FEATURE.json --machine NAME [screencast.py's options]

Four things differ: no title card, a take that stopped early is refused, the
rings on clicks are timed on what the clicks changed, and the take is copied over the virtual Mac's own network, in a second where the skill's
chunks take many minutes.
"""
import json
import re
import statistics
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path, PurePosixPath

sys.path.insert(0, sys.argv.pop(1) + "/scripts")
import screencast  # noqa: E402

PORT = "8765"
# Filmed after the last scene: macOS can discard the last 40 s of a take.
screencast.TAIL = 51.0


def no_title(_text, _lang, path):
    subprocess.run(["magick", "-size", "2x2", "xc:none", f"PNG32:{path}"], check=True)


def pull(name, remote, local):
    movie = PurePosixPath(remote)
    address = screencast.machine(name, "exec", "--", "ipconfig", "getifaddr", "en0").strip()
    # Only the movie is served, from a folder of its own, while it is copied.
    server = screencast.sh(
        name, 'd=$(mktemp -d) && ln "$1" "$d/" && cd "$d" && '
              '{ nohup python3 -m http.server "$3" --bind "$2" >/dev/null 2>&1 & echo "$! $d"; }',
        remote, address, PORT)
    pid, folder = re.search(r"(\d+) (/\S+)", server).groups()
    try:
        time.sleep(1)
        subprocess.run(["curl", "-sSf", "--retry", "5", "--retry-connrefused", "-o", str(local),
                        f"http://{address}:{PORT}/{movie.name}"], check=True)
    finally:
        # With its link, which would keep the movie on the disk once deleted.
        screencast.sh(name, 'kill "$1"; rm -r "$2"', pid, folder)
    theirs = screencast.sh(name, 'shasum -a 256 "$1"', remote).split()[0]
    if theirs != screencast.run("shasum", "-a", "256", str(local)).split()[0]:
        sys.exit("the copied movie does not match the guest's SHA-256")
    # macOS sometimes drops a recording midway, or more of its end than TAIL,
    # which would freeze the film. The scenes come after a warm-up.
    scenes = json.loads(Path(sys.argv[1]).read_text())["segments"]
    planned = screencast.WARMUP + sum(scene["hold"] for scene in scenes)
    recorded = screencast.duration(local)
    if recorded < planned:
        sys.exit(f"the recording stopped after {recorded:.0f} s of {planned:.0f}: record it again")


def changed(movie, at):
    """Find the strongest transition near a click, ignoring earlier typing and cursor motion."""
    wide, high, fps, before = 160, 90, 30, 0.6
    raw = subprocess.run(
        ["ffmpeg", "-v", "error", "-ss", f"{at - before:.3f}", "-t", "1.2", "-i", str(movie), "-vf",
         f"fps={fps},crop=iw:ih*0.92:0:ih*0.03,scale={wide}:{high},format=gray", "-f", "rawvideo", "-"],
        check=True, capture_output=True).stdout
    size = wide * high
    frames = [raw[i:i + size] for i in range(0, len(raw) - size + 1, size)]
    changes = ((sum(abs(a - b) for a, b in zip(left, right)), i)
               for i, (left, right) in enumerate(zip(frames, frames[1:]), 1))
    difference, frame = max(changes, default=(0, 0))
    if difference < 0.6 * size:
        return None
    return frame / fps - before


def launch(name, *args):
    # Simple's scheduler goes on without the app, under the same name: the
    # skill would wait for it to quit. Simple may start it again as it closes.
    screencast.sh(name, """pkill -f sheprd-acp-real; quiet=0
for _ in $(seq 40); do
  if pkill -f Simple.app/Contents/MacOS; then quiet=0; else quiet=$((quiet + 1)); fi
  [ $quiet -ge 4 ] && exit 0
  sleep 0.5
done
echo "Simple does not stop in the guest" >&2; exit 1""")
    skills_launch(name, *args)


def render(spec, *args):
    """The skill's, with its rings where the clicks are seen: it places a take
    by a key pressed at a known time, which reaches a busy guest seconds late."""
    take, clicks = args[4] / args[5] / "screen.mov", args[9]
    with ThreadPoolExecutor(6) as pool:
        lags = [lag for lag in pool.map(lambda click: changed(take, click[0]), clicks) if lag is not None]
    if lags:
        spec["click_offset"] = statistics.median(lags) - 0.05
        print(f"clicks are seen {statistics.median(lags):+.2f} s from their times")
    return skills_render(spec, *args)


if __name__ == "__main__":
    screencast.title_card = no_title
    screencast.pull = pull
    skills_render, screencast.render = screencast.render, render
    skills_launch, screencast.launch = screencast.launch, launch
    screencast.main()
