#!/usr/bin/env python3
"""How long Simple takes to open: `just startbench [--before BINARY]`.

Opens the app several times, each with folders of its own holding a profile
as people have it after a while: `--windows N` chat windows, all but the
shown one off screen. Reads the startup log (`MOONFRAME_STARTUP_LOG`) and
reports, as medians and minimums from the process's start:

  loaded   the shell and its mods are loaded
  drawn    the first frame's elements are built
  instr    instructions the process ran in its first seconds, which other
           work on the machine hardly changes

With `--before`, another build runs alternately with this one, on the same
folders. No chat of the user's is touched and no agent answers: its home is
empty and its PATH holds the system's programs alone. `--app` is another example's name; `--profile DIR` copies a profile's
folder (its settings and mods; chats are not in it) instead of making one.
"""

import argparse
import ctypes
import json
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import tabbench  # noqa: E402
from profiles import profiles  # noqa: E402

REPO = tabbench.REPO
STAGE = re.compile(r"moonframe_startup stage=(\S+) ms=\S+ wall_us=(\d+)")
MARKS = {"loaded": "workspace_load_done", "drawn": "gpui_first_view_done"}
# A window as an agent writes one: rows from a provider, and a component.
WINDOW = """local card = use "card"
return mod {
    title = "Window %d",
    init = function(previous) return previous or { done = {} } end,
    update = function(state, msg) state.done[msg] = not state.done[msg] end,
    view = function(state, app)
        local rows = {}
        for index = 1, 60 do
            table.insert(rows, card { title = `Stop {index}`, ui.text { `{#(app.mods or {})} windows`, tone = "muted" } })
        end
        return ui.column { scroll = true, table.unpack(rows) }
    end,
}
"""


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--app", default="simple")
    parser.add_argument("--binary", default=str(REPO / "target/release/moonframe"))
    parser.add_argument("--before", help="another build, run alternately with this one")
    parser.add_argument("--before-app", help="the app's folder for that build (default: the same)")
    parser.add_argument("--profile", help="a profile's folder to copy")
    parser.add_argument("--windows", type=int, default=20)
    parser.add_argument("--runs", type=int, default=7)
    parser.add_argument("--seconds", type=float, default=3, help="how long each run lasts once drawn")
    parser.add_argument("--foreground", action="store_true")
    return parser.parse_args()


def instructions(pid):
    """Instructions `pid` ran so far (macOS), or None."""
    if sys.platform != "darwin":
        return None
    # ri_instructions' place in rusage_info_v4, in 64-bit words.
    buffer = (ctypes.c_uint64 * 64)()
    if ctypes.CDLL(None).proc_pid_rusage(pid, 4, ctypes.byref(buffer)) != 0:
        return None
    return buffer[31]


def folders(args, app, out):
    """Folders of a run's own, with the app linked and its windows made."""
    root = Path(tempfile.mkdtemp(prefix="run-", dir=out))
    env = {k: v for k, v in tabbench.isolated_env(root).items() if not k.startswith(("HERDR", "HC_", "SHEPRD"))}
    for name in ("home", "tmp"):
        (root / name).mkdir()
    env.update(HOME=str(root / "home"), TMPDIR=str(root / "tmp"), PATH="/usr/bin:/bin", MOONFRAME_STARTUP_LOG="1")
    env["RUST_LOG"] = "warn"
    user = root / "user"
    own = user / "profiles" / args.app
    tabbench.link_app(args.binary, user, env, app)
    if args.profile:
        # Its packages are this app, linked above.
        skip = shutil.ignore_patterns("packages", "packages.toml")
        shutil.copytree(args.profile, own, symlinks=True, ignore=skip, dirs_exist_ok=True)
    else:
        for index in range(1, args.windows + 1):
            window = own / "mods" / f"window-{index}"
            window.mkdir(parents=True)
            (window / "main.luau").write_text(WINDOW % index)
    return env, user


def launch(binary, args, env, user, log):
    command = [binary, "--user", str(user), "--profile", args.app, "--release"]
    if not args.foreground:
        command.append("--background")
    found, started = {}, time.time()
    with open(log, "w") as output:
        app = subprocess.Popen(command, env=env, stdout=output, stderr=output, cwd=user)
        try:
            deadline = time.monotonic() + 60
            while MARKS["drawn"] not in found and time.monotonic() < deadline and app.poll() is None:
                time.sleep(0.05)
                found = dict(STAGE.findall(log.read_text(errors="replace")))
            time.sleep(args.seconds)
            ran = instructions(app.pid)
        finally:
            tabbench.stop(app)
    if MARKS["drawn"] not in found:
        sys.exit(f"startbench: nothing was drawn; see {log}")
    row = {name: int(found[stage]) / 1000 - started * 1000 for name, stage in MARKS.items()}
    return row | ({"instr": ran / 1e9} if ran else {})


def main():
    args = parse_args()
    args.binary = str(Path(args.binary).resolve())
    app = REPO / "apps/simple" if args.app == "simple" else profiles()[args.app]
    builds = {"now": (args.binary, app)}
    if args.before:
        old = Path(args.before_app).resolve() if args.before_app else app
        builds = {"before": (str(Path(args.before).resolve()), old)} | builds
    # A short path: sockets are made in it.
    out = Path(tempfile.mkdtemp(prefix="startbench-", dir="/tmp"))
    made = {name: folders(args, app, out) for name, (_, app) in builds.items()}
    rows = {name: [] for name in builds}
    # The first launch of each fills its caches, and is not counted.
    for index in range(args.runs + 1):
        order = list(builds)[:: -1 if index % 2 else 1]
        for name in order:
            row = launch(builds[name][0], args, *made[name], out / f"{name}-{index}.log")
            if index:
                rows[name].append(row)
    (out / "start.json").write_text(json.dumps(rows, indent=2) + "\n")
    print(f"{'':8}{'loaded ms':>18}{'drawn ms':>18}{'instr (1e9)':>18}   median (min), {args.runs} runs")
    for name, found in rows.items():
        cells = []
        for key, digits in (("loaded", 0), ("drawn", 0), ("instr", 2)):
            values = [row[key] for row in found if key in row]
            cells.append(f"{statistics.median(values):.{digits}f} ({min(values):.{digits}f})" if values else "-")
        print(f"{name:8}" + "".join(f"{cell:>18}" for cell in cells))
    print(f"logs: {out}")


if __name__ == "__main__":
    main()
