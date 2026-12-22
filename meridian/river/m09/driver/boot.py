"""Launch one disposable Meridian lab guest and verify its display and keyboard."""

import argparse
import json
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zlib


WIDTH, HEIGHT = 1280, 720
STRIDE = WIDTH * 3
BLUE, GREEN = bytes.fromhex("204080"), bytes.fromhex("207050")
MARKERS = {b"M09 READY": "READY", b"M09 INPUT": "INPUT", b"M09 POWEROFF": "POWEROFF"}


def command(images, qmp, accel, interactive):
    args = "console=ttyAMA0 rdinit=/init meridian.lab=1 panic=1"
    if interactive:
        args += " meridian.interactive=1"
    return [
        "qemu-system-aarch64", "-no-user-config", "-nodefaults", "-no-reboot",
        "-machine", "virt", "-accel", accel, "-cpu", "host" if accel == "hvf" else "cortex-a72",
        "-m", "2048", "-smp", "2", "-nic", "none", "-display", "default" if interactive else "none",
        "-device", "virtio-gpu-pci,xres=1280,yres=720",
        "-device", "virtio-keyboard-pci", "-device", "virtio-tablet-pci",
        "-kernel", str(images / "Image"), "-initrd", str(images / "initramfs.gz"),
        "-append", args, "-serial", "file:serial.log",
        "-qmp", f"unix:{qmp},server=on,wait=off",
    ]


def read_frame(path):
    """Read QEMU's binary P6 format without skipping whitespace in pixel data."""
    with path.open("rb") as stream:
        if stream.readline(32) != b"P6\n":
            raise ValueError("expected QEMU P6 screendump")
        size = stream.readline(64).split()
        if size != [b"1280", b"720"]:
            raise ValueError(f"expected 1280x720, got {size!r}")
        if stream.readline(32) != b"255\n":
            raise ValueError("expected 8-bit color")
        rgb = stream.read(STRIDE * HEIGHT + 1)
        if len(rgb) != STRIDE * HEIGHT:
            raise ValueError("wrong screendump length")
        return rgb


def png(rgb):
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data)))

    header = struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0)
    rows = b"".join(b"\0" + rgb[i:i + STRIDE] for i in range(0, len(rgb), STRIDE))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(rows, 3)) + chunk(b"IEND", b""))


def samples(rgb):
    for x in (WIDTH // 4, 3 * WIDTH // 4):
        for y in (HEIGHT // 2, 3 * HEIGHT // 4):
            offset = y * STRIDE + x * 3
            yield rgb[offset:offset + 3]


def _console_line(before, after, top, column, text):
    # M09 foot uses 13x26 cells and 24px of left padding. Look for new
    # light strokes on green in several scanlines per letter, allowing
    # antialiasing to vary. Spaces must separate the words.
    for col, char in enumerate(text, column):
        left = WIDTH // 2 + 24 + col * 13
        rows = 0
        for y in range(top + 2, top + 24):
            start = y * STRIDE + (left + 1) * 3
            for i in range(start, start + 11 * 3, 3):
                if min(after[i:i + 3]) >= 180:
                    if char == " ":
                        return False
                    if before[i:i + 3] == GREEN:
                        rows += 1
                        break
        if char != " " and rows < 6:
            return False
    return True


def visible_change(before, after):
    # The block cursor already covers the "m" of "› meridian" in ready.png.
    return (_console_line(before, after, 310, 3, "eridian")
            and _console_line(before, after, 336, 3, "Meridian received"))


def _check_failure(line):
    if line.split(maxsplit=2)[:2] == [b"M09", b"FAIL"]:
        raise RuntimeError(line.decode("utf-8", "replace").strip())


class Guest:
    """Consume the serial log incrementally, including the last bytes at exit."""

    def __init__(self, process, log, deadline):
        self.process = process
        self.log = log
        self.deadline = deadline
        self.pending = b""
        self._pending_expected = None
        self.seen = set()
        self.expected = "READY"

    def poll(self, stage):
        status = self.process.poll()
        lines = (self.pending + self.log.read()).split(b"\n")
        tail = lines.pop()
        for index, line in enumerate(lines):
            _check_failure(line)
            name = MARKERS.get(line[:-1] if line.endswith(b"\r") else line)
            if name is None:
                continue
            # A fragment read before Return cannot become a valid response
            # just because its newline arrived after Return.
            started = self._pending_expected if index == 0 and self.pending else self.expected
            if self.deadline is not None and (
                    name != started or name != self.expected or name in self.seen):
                raise RuntimeError(f"unexpected M09 {name} during {stage}")
            self.seen.add(name)
            self.expected = None
            print(f"M09 {name}", flush=True)
        if lines or not self.pending:
            self._pending_expected = self.expected
        self.pending = tail
        if status is not None:
            # A truncated diagnostic is still useful, but EOF cannot certify success.
            _check_failure(tail)
            if status or (self.deadline is not None and "POWEROFF" not in self.seen):
                raise RuntimeError(f"QEMU exited with status {status} during {stage}")
            return True
        if self.deadline is not None and time.monotonic() >= self.deadline:
            raise TimeoutError(f"timed out during {stage}")
        return False

    def wait(self, marker):
        while marker not in self.seen:
            self.poll(f"waiting for M09 {marker}")
            if marker not in self.seen:
                time.sleep(0.05)

    def wait_exit(self):
        while not self.poll("waiting for exit"):
            time.sleep(0.1)


class Monitor:
    """One synchronous QMP request at a time. Events may precede any reply."""

    def __init__(self, stream, guest):
        self.stream = stream
        self.guest = guest
        if "QMP" not in self.receive():
            raise RuntimeError("missing QMP greeting")
        self.execute("qmp_capabilities")

    def receive(self):
        while True:
            self.guest.poll("receiving QMP reply")
            line = self.stream.readline()
            if not line:
                raise RuntimeError("QMP disconnected")
            message = json.loads(line)
            if "event" not in message:
                return message

    def execute(self, name, **arguments):
        self._execute(name, arguments)

    def _execute(self, name, arguments, marker=None):
        self.guest.poll(name)
        request = {"execute": name, "arguments": arguments}
        self.stream.write(json.dumps(request).encode() + b"\r\n")
        self.stream.flush()
        if marker is not None:
            self.guest.expected = marker
        reply = self.receive()
        if "return" not in reply:
            raise RuntimeError(f"{name}: {reply}")

    def type_line(self, word, marker):
        for key in [*word, "ret"]:
            events = [
                {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": key}}}
                for down in (True, False)
            ]
            self._execute("input-send-event", {"events": events}, marker if key == "ret" else None)
            time.sleep(0.06)
        self.guest.wait(marker)

    def capture(self, output, before=None):
        # READY and INPUT can precede the corresponding scanout by several frames.
        end = time.monotonic() + 20
        path = output.with_suffix(".ppm")
        while True:
            self.execute("screendump", filename=path.name, format="ppm")
            try:
                rgb = read_frame(path)
            except ValueError as error:
                reason = str(error)
            else:
                colors = list(samples(rgb))
                if colors != [BLUE, BLUE, GREEN, GREEN]:
                    reason = f"unexpected colors {[c.hex() for c in colors]}"
                elif before is not None and not visible_change(before, rgb):
                    reason = "no visible response to meridian"
                else:
                    output.write_bytes(png(rgb))
                    path.unlink()
                    return rgb
            if time.monotonic() >= end:
                raise TimeoutError(f"{output.name}: {reason}")
            time.sleep(0.2)


def verify(guest, address, evidence):
    guest.wait("READY")
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(5)
        sock.connect(address)
        with sock.makefile("rwb") as stream:
            monitor = Monitor(stream, guest)
            before = monitor.capture(evidence / "ready.png")
            monitor.type_line("meridian", "INPUT")
            monitor.capture(evidence / "input.png", before)
            monitor.type_line("quit", "POWEROFF")
    guest.wait_exit()


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def run(images, evidence, accel, interactive):
    for name in ("Image", "initramfs.gz"):
        if not (images / name).is_file():
            raise FileNotFoundError(images / name)
    evidence.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(prefix="m09-", dir="/tmp") as private:
        address = str(Path(private) / "qmp")
        # Relative QEMU filenames avoid option parsing of user-supplied paths.
        with (evidence / "serial.log").open("w+b") as log, (evidence / "qemu.log").open("wb") as err:
            process = subprocess.Popen(
                command(images.absolute(), address, accel, interactive),
                cwd=evidence, stdin=subprocess.DEVNULL, stdout=err, stderr=subprocess.STDOUT,
            )
            try:
                deadline = None if interactive else time.monotonic() + (360 if accel == "tcg" else 120)
                guest = Guest(process, log, deadline)
                if interactive:
                    guest.wait_exit()
                else:
                    verify(guest, address, evidence)
            finally:
                stop(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("image_dir", type=Path)
    parser.add_argument("new_evidence_dir", type=Path)
    parser.add_argument("--interactive", action="store_true", help="show QEMU and leave input to you")
    parser.add_argument("--accel", choices=("hvf", "tcg"), default="hvf")
    args = parser.parse_args()
    try:
        run(args.image_dir, args.new_evidence_dir, args.accel, args.interactive)
    except (OSError, RuntimeError, ValueError) as error:
        print(f"M09: {error} (evidence directory {args.new_evidence_dir})", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    print("Interactive session ended." if args.interactive else "M09 verification passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
