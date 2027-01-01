#!/usr/bin/env python3
"""Compare two packaged Linux Simple builds with a fresh home per launch.

    python3 scripts/bench-simple-idle.py old/Simple new/Simple --pairs 10

Needs Xvfb, xdotool, dbus-run-session and python3-psutil. Put the same agent
on PATH for both builds. Simple may start the agent but sends no prompt.
Only the shader cache is shared. Compare helper counts as well as PSS.
The tree includes the agent and external tools. The app includes both
the window and its stdio servers, even when shipped as a separate binary.
The first view time excludes the compositor and provider responses.
"""

import argparse
import errno
import json
import os
import re
import shutil
import signal
import statistics
import subprocess
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

import psutil


@contextmanager
def running(command, **kwargs):
    with subprocess.Popen(command, start_new_session=True, **kwargs) as process:
        try:
            yield process
        finally:
            try:
                os.killpg(process.pid, signal.SIGTERM)
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass


@contextmanager
def fresh_home():
    # An agent's own Git subprocess can finish writing a cache just after
    # the app exits. Retry only that race, never hide a cleanup failure.
    home = Path(tempfile.mkdtemp())
    try:
        yield home
    finally:
        for attempt in range(6):
            try:
                shutil.rmtree(home)
                break
            except OSError as error:
                if error.errno != errno.ENOTEMPTY or attempt == 5:
                    raise
                time.sleep(0.1 * (attempt + 1))


def sample(window, servers):
    totals = dict(tree=0, app=0, helpers=0, anonymous=0, files=0, shared=0, swap=0)
    for process in [window, *window.children(recursive=True)]:
        try:
            exe = process.exe()
            lines = Path(f"/proc/{process.pid}/smaps_rollup").read_text().splitlines()
        except (FileNotFoundError, ProcessLookupError, psutil.NoSuchProcess):
            if process == window:
                raise
            continue  # Short-lived agent subprocess.
        kb = {key: int(value.split()[0]) for key, value in
              (line.split(":", 1) for line in lines[1:])}
        totals["tree"] += kb["Pss"]
        if exe not in servers:
            continue
        totals["helpers"] += int(process != window)
        totals["app"] += kb["Pss"]
        totals["anonymous"] += kb["Pss_Anon"]
        totals["files"] += kb["Pss_File"]
        totals["shared"] += kb["Pss_Shmem"]
        totals["swap"] += kb["SwapPss"]
    return totals


def measure(bundle, home, cache):
    exe = bundle / "bin/moonframe-simple"
    servers = {str(exe.resolve()), str((bundle / "share/moonframe-simple/moonframe-mcp").resolve())}
    state = home / ".local/state/moonframe"
    state.mkdir(parents=True)
    for name in ("update-checked", "update-checked-all", "plugins-checked"):
        (state / f"{name}-simple").touch()
    # Don't pass the caller's desktop sockets, credentials or agent settings.
    env = {k: os.environ[k] for k in ("PATH", "LD_LIBRARY_PATH", "VK_ICD_FILENAMES", "LP_NUM_THREADS")
           if k in os.environ}
    env.update(HOME=str(home), XDG_RUNTIME_DIR=str(home), XDG_SESSION_TYPE="x11", LANG="C.UTF-8",
               MESA_SHADER_CACHE_DIR=str(cache), MOONFRAME_STARTUP_LOG="1")
    conf = home / "bus.conf"
    conf.write_text('<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>'
                    '<policy context="default"><allow send_destination="*"/>'
                    '<allow receive_sender="*"/><allow own="*"/></policy></busconfig>')
    x11 = ["Xvfb", "-displayfd", "1", "-screen", "0", "1280x900x24", "-nolisten", "tcp"]
    with running(x11, env=env, stdout=subprocess.PIPE) as display:
        env["DISPLAY"] = f":{int(display.stdout.readline())}"
        command = ["dbus-run-session", f"--config-file={conf}", "--", "sh", "-c",
                   'echo $$ > pid; exec "$1"', "start", str(exe)]
        with (home / "log").open("w") as log, running(command, env=env, cwd=home, stdout=log,
                                                     stderr=log) as session:
            for _ in range(200):
                if session.poll() is not None:
                    raise RuntimeError(f"{exe} exited before opening a window")
                windows = subprocess.run(["xdotool", "search", "--onlyvisible", "--class", "."],
                                         env=env, capture_output=True, text=True).stdout.split()
                if windows:
                    break
                time.sleep(0.1)
            else:
                raise TimeoutError(f"{exe} never opened a window")
            win = windows[-1]
            subprocess.run(["xdotool", "windowmove", win, "0", "0", "windowsize", win, "1030", "710"],
                           env=env, check=True)
            window = psutil.Process(int((home / "pid").read_text()))
            if window.exe() != str(exe.resolve()):
                raise RuntimeError("unexpected window process")
            time.sleep(4)
            rows = []
            for _ in range(5):
                rows.append(sample(window, servers))
                time.sleep(0.5)
            # Let Simple close its DB and reap its children before removing
            # the temporary profile. The session guard also covers a crash.
            children = window.children(recursive=True)
            window.terminate()
            try:
                window.wait(timeout=3)
            except psutil.TimeoutExpired:
                window.kill()
                window.wait(timeout=3)
            # The agent can use a process group of its own. Wait for the
            # children we observed so one trial cannot affect the next.
            _, remaining = psutil.wait_procs(children, timeout=1)
            for child in remaining:
                try:
                    child.terminate()
                except psutil.NoSuchProcess:
                    pass
            psutil.wait_procs(remaining, timeout=2)
            first = re.search(r"stage=gpui_first_view_done ms=([\d.]+)", (home / "log").read_text(errors="replace"))
            if not first or any(row["swap"] for row in rows):
                raise RuntimeError("missing first view or app swapped during measurement")
            counts = {row["helpers"] for row in rows}
            if len(counts) != 1:
                raise RuntimeError(f"helper count changed during measurement: {counts}")
            result = {key: statistics.median(r[key] for r in rows) / 1024
                      for key in ("app", "anonymous", "files", "shared", "tree")}
            return dict(result, helpers=counts.pop(), first_ms=float(first[1]))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--pairs", type=int, default=10)
    args = parser.parse_args()
    if args.pairs < 1:
        parser.error("--pairs must be positive")
    builds = {"before": args.before.resolve(), "after": args.after.resolve()}
    results = {name: [] for name in builds}
    with tempfile.TemporaryDirectory() as tmp:
        for pair in range(args.pairs + 1):
            for name in (builds if pair % 2 else reversed(builds)):
                with fresh_home() as home:
                    row = measure(builds[name], home, Path(tmp))
                if pair:  # Warm both builds before keeping any samples.
                    results[name].append(row)
                    print(json.dumps(dict(pair=pair, build=name, **row)), flush=True)
    print("Medians in MiB PSS, first view in ms")
    for name, rows in results.items():
        print(name, {k: round(statistics.median(r[k] for r in rows), 2) for k in rows[0]})
    counts = {row["helpers"] for rows in results.values() for row in rows}
    if len(counts) != 1:
        raise SystemExit(f"Different helper counts {counts}, check agent startup before comparing.")


if __name__ == "__main__":
    main()
