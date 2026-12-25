"""Boot the desktop with a look, to use it or to check it with a real mouse."""

import argparse
from contextlib import contextmanager
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m10"))
import desktop
from desktop import boot


def command(images, address, accel, interactive, fd):
    args = desktop.command(images, address, accel, interactive, fd)
    args[args.index("-append") + 1] += " meridian.m16=1"
    return args


class Machine:
    """A running guest: its log, and a keyboard and mouse that act on it."""

    def __init__(self, process, log):
        self.process, self.log = process, log
        self.monitor = None
        self.seen = 0

    def poll(self, _stage):
        """The monitor calls this around every request."""

    def text(self):
        return self.log.read_text(errors="replace")

    def wait(self, pattern, seconds=30):
        """Wait for a new log line, and return its match."""
        end = time.monotonic() + seconds
        while True:
            text = self.text()
            found = re.compile(pattern).search(text, self.seen)
            if found:
                self.seen = found.end()
                return found
            if "M09 FAIL" in text:
                raise RuntimeError(text[text.index("M09 FAIL"):].splitlines()[0])
            if self.process.poll() is not None or time.monotonic() > end:
                raise RuntimeError(f"no {pattern!r}, the log ends with:\n{text[-800:]}")
            time.sleep(0.02)

    def send(self, *events):
        self.monitor.execute("input-send-event", events=list(events))

    def key(self, *keys, after=0.0):
        for down in (True, False):
            self.send(*({"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": k}}}
                        for k in (keys if down else keys[::-1])))
        time.sleep(after)

    def type(self, text, gap=0.05):
        names = {" ": "spc", ".": "dot", "/": "slash", "-": "minus", "\n": "ret", ",": "comma",
                 "=": "equal", "'": "apostrophe", ";": "semicolon"}
        shifted = {"~": "grave_accent", "#": "3", "*": "8", "|": "backslash", ">": "dot",
                   "_": "minus", '"': "apostrophe", "$": "4", "&": "7", ":": "semicolon"}
        for char in text:
            if char in shifted or char.isupper():
                self.key("shift", shifted.get(char, char.lower()), after=gap)
            else:
                self.key(names.get(char, char), after=gap)

    def point(self, x, y):
        self.send(*({"type": "abs", "data": {"axis": axis, "value": round(value * 32767 / size)}}
                    for axis, value, size in (("x", x, boot.WIDTH), ("y", y, boot.HEIGHT))))
        self.at = (x, y)

    def glide(self, x, y, seconds=0.5):
        """Move as a hand does: slow, fast, slow."""
        (x0, y0), steps = getattr(self, "at", (640, 360)), max(1, round(seconds * 60))
        for i in range(1, steps + 1):
            t = i / steps
            t = t * t * (3 - 2 * t)
            self.point(x0 + (x - x0) * t, y0 + (y - y0) * t)
            time.sleep(seconds / steps)

    def button(self, down):
        self.send({"type": "btn", "data": {"down": down, "button": "left"}})

    def click(self, x, y, seconds=0.0):
        self.glide(x, y, seconds) if seconds else self.point(x, y)
        time.sleep(0.05)
        self.button(True)
        time.sleep(0.05)
        self.button(False)

    def drag(self, start, end, seconds=0.5):
        self.point(*start)
        time.sleep(0.05)
        self.button(True)
        time.sleep(0.1)
        self.glide(*end, seconds)
        time.sleep(0.05)
        self.button(False)

    def picture(self, path):
        """Save the screen as a PNG and return its pixels."""
        ppm = path.with_suffix(".ppm").absolute()
        self.monitor.execute("screendump", filename=str(ppm), format="ppm")
        rgb = boot.read_frame(ppm)
        ppm.unlink()
        path.write_bytes(boot.png(rgb))
        return rgb


def connect(path, machine):
    end = time.monotonic() + 10
    while True:
        sock = socket.socket(socket.AF_UNIX)
        sock.settimeout(5)
        try:
            sock.connect(path)
            return boot.Monitor(sock.makefile("rwb"), machine)
        except OSError:
            sock.close()
            if time.monotonic() > end:
                raise
            time.sleep(0.02)


@contextmanager
def machine(images, out, home, accel="hvf", edit=lambda args: args):
    """Boot a guest without a window, and stop it whatever happens."""
    with desktop.disk(images, home) as fd, \
            tempfile.TemporaryDirectory(prefix="m16-", dir="/tmp") as sockets, \
            (out / "qemu.log").open("wb") as err:
        address = f"{sockets}/qmp"
        args = edit(command(images, address, accel, False, fd))
        process = subprocess.Popen(args, pass_fds=(fd,), cwd=out, stdin=subprocess.DEVNULL,
                                   stdout=err, stderr=err)
        guest = Machine(process, out / "serial.log")
        try:
            (out / "serial.log").touch()
            guest.monitor = connect(address, guest)
            yield guest
        finally:
            boot.stop(process)


def interactive(images, home):
    with desktop.disk(images, home) as fd, tempfile.TemporaryDirectory(dir="/tmp") as tmp:
        args = command(images, f"{tmp}/qmp", "hvf", True, fd)
        subprocess.run(args, pass_fds=(fd,), cwd=tmp, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("images", type=Path, help="folder made by m09/build.sh --desktop")
    parser.add_argument("home", type=Path, help="folder for the home disk, made if missing")
    args = parser.parse_args()
    interactive(args.images, args.home)


if __name__ == "__main__":
    main()
