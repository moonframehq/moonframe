"""Boot Meridian M10 interactively or verify save, shutdown and restore."""

import argparse
from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m09" / "driver"))
import boot


def signature(stream):
    info = os.fstat(stream.fileno())
    if not stat.S_ISREG(info.st_mode) or info.st_size != 64 * 1024 * 1024:
        raise ValueError("expected a 64 MiB home image")
    block = os.pread(stream.fileno(), 136, 1024)
    if block[56:58] != b"\x53\xef" or block[120:].rstrip(b"\0") != b"MeridianHome":
        raise ValueError("unexpected home image signature")


def validate(stream):
    info = os.fstat(stream.fileno())
    if info.st_nlink != 1 or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise ValueError("expected a private home image")
    signature(stream)


@contextmanager
def disk(images, folder):
    # A missing disk inside an existing directory is a failure, never a reset.
    try:
        folder.mkdir(mode=0o700)
    except FileExistsError:
        fresh = False
    else:
        fresh = True
    directory = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        info = os.fstat(directory)
        if info.st_uid != os.getuid() or info.st_mode & 0o077:
            raise ValueError("home directory must be private")
        if fresh:
            with (images / "home-template.raw").open("rb") as src:
                signature(src)
                flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
                with os.fdopen(os.open("home.raw", flags, 0o600, dir_fd=directory), "wb") as out:
                    shutil.copyfileobj(src, out)
                    out.flush()
                    os.fsync(out.fileno())
        flags = os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK
        with os.fdopen(os.open("home.raw", flags, dir_fd=directory), "r+b") as home:
            validate(home)
            os.set_blocking(home.fileno(), True)
            fcntl.flock(home, fcntl.LOCK_EX | fcntl.LOCK_NB)
            yield home.fileno()
    finally:
        os.close(directory)


def command(images, address, accel, interactive, fd):
    args = boot.command(images.absolute(), address, accel, interactive)
    # Keep asynchronous ext4 mount notices out of the serial handshake.
    args[args.index("-append") + 1] += " quiet meridian.m10=1"
    if not interactive:
        args[args.index("-append") + 1] += " meridian.verify=1"
    # Our flock spans both boots. QEMU byte-range locks on a passed fd
    # are unavailable with some macOS QEMU builds.
    # Pass the checked descriptor across exec. QEMU never reopens a host pathname.
    block = {"driver": "raw", "node-name": "home",
             "file": {"driver": "file", "filename": "/dev/fdset/1", "locking": "off"}}
    return args + ["-add-fd", f"fd={fd},set=1", "-blockdev", json.dumps(block),
                   "-device", "virtio-blk-pci,drive=home"]


class Desktop:
    def __init__(self, process, log, deadline):
        self.process, self.log, self.deadline = process, log, deadline
        self.pending = b""
        self.expected = ["M10 HOME", "M10 READY"]
        self.off = False
        self.started = None

    def poll(self, stage):
        status = self.process.poll()
        lines = (self.pending + self.log.read()).split(b"\n")
        self.pending = lines.pop()
        for index, raw in enumerate(lines):
            line = raw.removesuffix(b"\r").decode("utf-8", "replace")
            if line.startswith("M09 FAIL"):
                raise RuntimeError(line)
            if line.startswith("M10 ") or line == "M09 POWEROFF":
                if self.deadline is not None and (
                        (index == 0 and self.started is not None and self.started is not self.expected)
                        or not self.expected or line != self.expected.pop(0)):
                    raise RuntimeError(f"unexpected marker {line} during {stage}")
                print(line, flush=True)
                self.off = line == "M09 POWEROFF"
        if not self.pending:
            self.started = None
        elif lines or self.started is None:
            self.started = self.expected
        if status is not None:
            if status or not self.off:
                raise RuntimeError(f"unclean QEMU exit {status} during {stage}")
            return True
        if self.deadline and time.monotonic() >= self.deadline:
            raise TimeoutError(f"{stage}, outstanding {self.expected}")
        return False

    def wait(self):
        while self.expected:
            self.poll("waiting for " + self.expected[0])
            time.sleep(0.05)

    def key(self, monitor, key, *markers, ctrl=False):
        self.poll("before input")
        self.expected = list(markers)
        keys = ["ctrl", key] if ctrl else [key]
        events = [{"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": k}}}
                  for down in (True, False) for k in (keys if down else reversed(keys))]
        monitor.execute("input-send-event", events=events)
        time.sleep(0.06)
        self.wait()


def visible(rgb, name):
    if rgb.count(bytes.fromhex("f7f5ef")) < 100000 or rgb.count(bytes.fromhex("192e39")) < 500:
        return False
    if name == "desktop":
        return True
    top = 334 if name == "files" else 144
    # Avoid the caret and require text across all three sections of the line.
    for x in (680, 712, 744):
        start = top * boot.STRIDE + x * 3
        rows = [rgb[i:i + 90] for i in range(start, start + 28 * boot.STRIDE, boot.STRIDE)]
        if sum(min(row) < 128 for row in rows) < 7:
            return False
    return True


def capture(monitor, folder, name, *, view=None):
    # A mapped GTK surface can precede scanout. Wait for the landscape
    # and paper, and in app views for ink across the fixture's first line.
    path = folder / (name + ".ppm")
    end = time.monotonic() + 15
    while True:
        time.sleep(0.2)
        monitor.execute("screendump", filename=path.name, format="ppm")
        rgb = boot.read_frame(path)
        if visible(rgb, view or name):
            break
        if time.monotonic() >= end:
            raise TimeoutError(f"missing desktop or text in {name}")
    path.with_suffix(".png").write_bytes(boot.png(rgb))
    path.unlink()


def exercise(guest, address, folder, restore, extra=None):
    guest.wait()
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(5)
        sock.connect(address)
        with sock.makefile("rwb") as stream:
            monitor = boot.Monitor(stream, guest)
            if restore:
                guest.key(monitor, "f", "M10 FILES RESTORED", "M10 FILES READY")
                capture(monitor, folder, "files")
                guest.key(monitor, "esc", "M10 FILES CLOSED")
                guest.key(monitor, "n", "M10 NOTES RESTORED", "M10 NOTES READY")
                capture(monitor, folder, "restored")
            else:
                capture(monitor, folder, "desktop")
                guest.key(monitor, "n", "M10 NOTES READY")
                for key in "morning tide":
                    guest.key(monitor, "spc" if key == " " else key)
                guest.key(monitor, "s", "M10 NOTES SAVED", ctrl=True)
                capture(monitor, folder, "saved")
            guest.key(monitor, "esc", "M10 NOTES CLOSED")
            if extra:
                extra(guest, monitor, folder, restore)
            guest.key(monitor, "q", "M10 VERIFIED", "M09 POWEROFF")


def launch(images, folder, accel, interactive, fd, restore=False, extra=None):
    folder.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(prefix="m10-", dir="/tmp") as private:
        address = str(Path(private) / "qmp")
        with (folder / "serial.log").open("w+b") as log, (folder / "qemu.log").open("wb") as err:
            process = subprocess.Popen(
                command(images, address, accel, interactive, fd), pass_fds=(fd,),
                cwd=folder, stdin=subprocess.DEVNULL, stdout=err, stderr=subprocess.STDOUT,
            )
            try:
                deadline = None if interactive else time.monotonic() + (360 if accel == "tcg" else 120)
                guest = Desktop(process, log, deadline)
                if not interactive:
                    exercise(guest, address, folder, restore, extra)
                while not guest.poll("shutdown"):
                    time.sleep(0.1)
            finally:
                boot.stop(process)


def main(extra=None):
    profile = getattr(extra, "profile", "M11") if extra else "M10"
    parser = argparse.ArgumentParser(description=extra.__doc__ if extra else __doc__, allow_abbrev=False)
    parser.add_argument("images", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--interactive", action="store_true")
    parser.add_argument("--home", type=Path, help="dedicated private disk directory for interactive use")
    parser.add_argument("--accel", choices=("hvf", "tcg"), default="hvf")
    args = parser.parse_args()
    if args.interactive != (args.home is not None):
        parser.error("use --interactive and --home together")
    try:
        args.evidence.mkdir(mode=0o700)
        with disk(args.images, args.home or args.evidence / "disk") as fd:
            launch(args.images, args.evidence / "first", args.accel, args.interactive, fd, extra=extra)
            if not args.interactive:
                launch(args.images, args.evidence / "second", args.accel, False, fd, restore=True, extra=extra)
    except (OSError, RuntimeError, ValueError) as error:
        print(f"{profile}: {error} (see {args.evidence})", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    print("Desktop shut down." if args.interactive else f"{profile} verification passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
