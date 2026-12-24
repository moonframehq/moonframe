#!/usr/bin/env python3
"""Runs the feature-screencast skill's recorder for this film:

  film.py SKILL_DIR FEATURE.json --machine NAME [screencast.py's options]

Three things differ: no title card, a take that stopped early is refused, and
it is copied over the virtual Mac's own network, in a second where the skill's
chunks take many minutes.
"""
import json
import re
import subprocess
import sys
import time
from pathlib import Path, PurePosixPath

sys.path.insert(0, sys.argv.pop(1) + "/scripts")
import screencast  # noqa: E402

PORT = "8765"
# Filmed after the last scene: macOS drops up to the last 20 s of a recording.
screencast.TAIL = 35.0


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


if __name__ == "__main__":
    screencast.title_card = no_title
    screencast.pull = pull
    screencast.main()
