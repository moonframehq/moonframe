#!/usr/bin/env python3
"""How long Simple takes to open: `just startbench [--before BINARY]`.

Opens the app several times, each with folders of its own holding a profile
as people have it after a while: `--windows N` chat windows, all but the
shown one off screen. Reads the startup log (`MOONFRAME_STARTUP_LOG`) and
reports, as medians and minimums from the process's start:

  loaded   the shell and its mods are loaded
  drawn    the first frame's elements are built
  chat     the conversation the app was left on can be read (`--no-chat`
           opens an empty app instead; `-` for an app other than Simple,
           and for a build from before `MOONFRAME_STARTUP_TEXT`)
  instr    instructions the process ran in its first seconds, which other
           work on the machine hardly changes

With `--before`, another build runs alternately with this one, on the same
folders. No chat of the user's is touched and no agent answers: its home is
empty, its conversations are made up, and the program that would start an
agent is a stand-in that says nothing, as the slowest agent does at first. `--app` is another example's name; `--profile DIR` copies a profile's
folder (its settings and mods; chats are not in it) instead of making one.
"""

import argparse
import ctypes
import json
import re
import shutil
import sqlite3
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
CHAT = {"chat": "startup_text_shown"}
# A word only the last answer of the conversation shown has.
WORD = "Quokkaville"
# Chats as someone has them after a while, the first being the one shown.
CHATS, TURNS = 30, 40
# Found on PATH before any the computer has. It ends by itself.
STAND_IN = "#!/bin/sh\n[ \"$1\" = agents ] && exit 1\nexec sleep 8\n"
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
    parser.add_argument("--no-chat", dest="chat", action="store_false")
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


def folders(args, binary, app, out):
    """Folders of a run's own, with the app linked and its windows made."""
    root = Path(tempfile.mkdtemp(prefix="run-", dir=out))
    env = {k: v for k, v in tabbench.isolated_env(root).items() if not k.startswith(("HERDR", "HC_", "SHEPRD"))}
    for name in ("home", "tmp", "bin"):
        (root / name).mkdir()
    for name in ("sheprd-acp", "herdr-acp"):
        (root / "bin" / name).write_text(STAND_IN)
        (root / "bin" / name).chmod(0o755)
    env.update(HOME=str(root / "home"), TMPDIR=str(root / "tmp"))
    env.update(PATH=f"{root / 'bin'}:/usr/bin:/bin", MOONFRAME_STARTUP_TEXT=WORD)
    env["RUST_LOG"] = "warn"
    user = root / "user"
    own = user / "profiles" / args.app
    tabbench.link_app(binary, user, env, app)
    env["MOONFRAME_STARTUP_LOG"] = "1"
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


def converse(args, env, user):
    """Leaves the app as if quit with a chat shown, once it ran and made its
    databases: chats whose agents ended, and what was said in them."""
    state, own = Path(env["XDG_STATE_HOME"]) / "moonframe", user / "profiles" / args.app
    now = int(time.time() * 1000)
    chats = [
        {"id": f"bench-{n}", "owner": "shell", "agent": "claude", "cwd": str(own / "mods" / f"window-{n}")}
        | {"created": now - n * 1000, "session": f"bench-session-{n}", "favorite": False, "ended": n > 6}
        for n in range(1, CHATS + 1)
    ]
    (state / "chat" / f"{args.app}.json").write_text(json.dumps({"chats": chats, "shown": ["bench-1"]}))
    with sqlite3.connect(state / "chat" / f"{args.app}.sqlite") as history:
        history.execute("DELETE FROM messages")
        history.execute("DELETE FROM chats")
        for n, chat in enumerate(chats, 1):
            history.execute(
                "INSERT INTO chats (n, id, owner, agent, cwd, created, session, title, asleep, updated, aged, heard)"
                " VALUES (?, ?, 'shell', 'claude', ?, ?, ?, ?, ?, ?, ?, 1)",
                (n, chat["id"], chat["cwd"], chat["created"], chat["session"], f"Trip {n}", n <= 6, now, now),
            )
            said = [
                (n, at, at % 2 == 0, f"Stop {at}: **walk** along the coast, then `lunch`.\n\n- a view\n- a beach\n" * 3)
                for at in range(TURNS * 2)
            ]
            said[-1] = (n, TURNS * 2 - 1, False, f"The last stop is {WORD}.")
            history.executemany("INSERT INTO messages (chat, at, user, text) VALUES (?, ?, ?, ?)", said)
    history.close()
    shell = {"reopens": True, "start": "last", "last": 1, "current": 1, "roomy": True}
    shell |= {"chats": [{"n": 1, "window": 1, "chat": "bench-1", "title": "Trip 1"}]}
    with sqlite3.connect(state / f"state-{args.app}.sqlite") as kept:
        kept.execute("INSERT OR REPLACE INTO state VALUES ('mod:shell', ?, ?)", (json.dumps(shell), now))
    kept.close()


def launch(binary, args, env, user, log, marks, optional):
    """One run's numbers. Those of `optional` are left out if never reached."""
    command = [binary, "--user", str(user), "--profile", args.app, "--release"]
    if not args.foreground:
        command.append("--background")
    found, started = {}, time.time()
    with open(log, "w") as output:
        app = subprocess.Popen(command, env=env, stdout=output, stderr=output, cwd=user)
        try:
            deadline = time.monotonic() + 60
            while not found.keys() >= set(marks.values()) and time.monotonic() < deadline and app.poll() is None:
                time.sleep(0.05)
                found = dict(STAGE.findall(log.read_text(errors="replace")))
            time.sleep(args.seconds)
            ran = instructions(app.pid)
            found = dict(STAGE.findall(log.read_text(errors="replace")))
        finally:
            tabbench.stop(app)
    if missing := [name for name, stage in marks.items() if stage not in found]:
        sys.exit(f"startbench: never {', '.join(missing)}; see {log}")
    row = {name: int(found[stage]) / 1000 - started * 1000 for name, stage in (marks | optional).items() if stage in found}
    return row | ({"instr": ran / 1e9} if ran else {})


def main():
    args = parse_args()
    # Only Simple opens on the conversation made up for it.
    args.chat = args.chat and args.app == "simple"
    args.binary = str(Path(args.binary).resolve())
    app = REPO / "apps/simple" if args.app == "simple" else profiles()[args.app]
    builds = {"now": (args.binary, app)}
    if args.before:
        old = Path(args.before_app).resolve() if args.before_app else app
        builds = {"before": (str(Path(args.before).resolve()), old)} | builds
    # A short path: sockets are made in it.
    out = Path(tempfile.mkdtemp(prefix="startbench-", dir="/tmp"))
    made = {name: folders(args, binary, app, out) for name, (binary, app) in builds.items()}
    rows = {name: [] for name in builds}
    # The first launch of each fills its caches, and is not counted.
    for index in range(args.runs + 1):
        order = list(builds)[:: -1 if index % 2 else 1]
        for name in order:
            if index and args.chat:
                converse(args, *made[name])
            chat = CHAT if index and args.chat else {}
            # A build from before the mark was added never makes it.
            marks, optional = (MARKS, chat) if name == "before" else (MARKS | chat, {})
            row = launch(builds[name][0], args, *made[name], out / f"{name}-{index}.log", marks, optional)
            if index:
                rows[name].append(row)
    (out / "start.json").write_text(json.dumps(rows, indent=2) + "\n")
    print(f"{'':8}{'loaded ms':>18}{'drawn ms':>18}{'chat ms':>18}{'instr (1e9)':>18}   median (min), {args.runs} runs")
    for name, found in rows.items():
        cells = []
        for key, digits in (("loaded", 0), ("drawn", 0), ("chat", 0), ("instr", 2)):
            values = [row[key] for row in found if key in row]
            cells.append(f"{statistics.median(values):.{digits}f} ({min(values):.{digits}f})" if values else "-")
        print(f"{name:8}" + "".join(f"{cell:>18}" for cell in cells))
    print(f"logs: {out}")


if __name__ == "__main__":
    main()
