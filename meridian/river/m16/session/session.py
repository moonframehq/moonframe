#!/usr/bin/python3
"""M16 guest supervisor: River, and a window manager that wears a look."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from base_session import connect_river, environment, guest_mode, log

BASE = Path("/opt/meridian")


def own_looks(source, home):
    """Copy the looks to the person's home once. Theirs to edit from then on."""
    looks = home / "Looks"
    looks.mkdir(exist_ok=True)
    for look in sorted(source.iterdir()):
        if not (looks / look.name).exists():
            # A copy cut short must not pass for a whole look on the next boot.
            partial = looks / f".{look.name}"
            shutil.rmtree(partial, ignore_errors=True)
            shutil.copytree(look, partial)
            partial.rename(looks / look.name)
    return looks


def stop(process):
    process.terminate()
    try:
        process.wait(5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def run(root):
    looks = own_looks(BASE / "looks", Path(os.environ["HOME"]))
    base = environment(os.environ, root)
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    river = subprocess.Popen(
        ["river", "-no-xwayland"], stdin=subprocess.DEVNULL, cwd=root, **quiet,
        # QEMU's screenshots leave out a hardware cursor.
        env=dict(base, LIBSEAT_BACKEND="seatd", WLR_BACKENDS="drm,libinput",
                 WLR_RENDERER="pixman", WLR_NO_HARDWARE_CURSORS="1"))
    try:
        display, stream = connect_river(root, river, time.monotonic() + 30)
        # Apps inherit this environment from the window manager.
        env = dict(base, WAYLAND_DISPLAY=display, GDK_BACKEND="wayland", NO_AT_BRIDGE="1",
                   GSETTINGS_BACKEND="memory", PYTHONNOUSERSITE="1", SHELL="/bin/sh",
                   ENV=str(BASE / "shellrc"))
        with stream:
            wm = subprocess.Popen(
                ["/usr/bin/meridian-river", "--looks", str(BASE / "desktop.json"), str(looks)],
                env=env, cwd=os.environ["HOME"], stdin=stream,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        try:
            with wm.stdout:
                for line in wm.stdout:
                    log(line.decode("utf-8", "replace").rstrip())
            if wm.wait() != 0:
                raise RuntimeError(f"window manager exited {wm.returncode}")
        finally:
            if wm.poll() is None:
                stop(wm)
    finally:
        if river.poll() is None:
            stop(river)


def main():
    guest_mode(Path("/proc/cmdline").read_text(), os.getuid(), os.geteuid())
    with tempfile.TemporaryDirectory(dir=os.environ["XDG_RUNTIME_DIR"]) as root:
        run(Path(root))


if __name__ == "__main__":
    sys.exit(main())
