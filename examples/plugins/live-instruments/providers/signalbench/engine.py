"""Framebench's moving gradient and Lightbox's scopes, on a local test card.

The RGB cells are both a lossless compact preview and the inputs to a
nearest-neighbour expansion into the native video ring. Each cell covers
the same number of pixels. Measurements include exposure and clipping.
"""

import json
import math
import os
import select
import struct
import sys
import time

OWNER = "live-instruments#shown"
WATCH = OWNER + "/live-instruments-session#run"
WIDTH, HEIGHT = 640, 360
COLUMNS, ROWS = 32, 5
BINS = 32
READINGS = 8
LEASE = 0.75
MAX_LINE = 1024


class Ring:
    """Lightbox's MFRING1 writer, specialised for RGBA8, with a fresh name.

    Never attach to or replace another instance's shared memory.
    """

    SLOTS = 3
    HEADER = 64
    SLOT = HEADER + WIDTH * HEIGHT * 4

    def __init__(self):
        from multiprocessing.shared_memory import SharedMemory

        name = "mfsi_" + os.urandom(6).hex()
        self.memory = SharedMemory(name=name, create=True, size=self.HEADER + self.SLOTS * self.SLOT)
        struct.pack_into("<8sI4xQQ", self.memory.buf, 0, b"MFRING1\0", self.SLOTS, self.SLOT, 0)

    def write(self, number, rows, captured):
        slot = self.HEADER + (number - 1) % self.SLOTS * self.SLOT
        view = self.memory.buf
        struct.pack_into("<QIIIIQI", view, slot, 0, WIDTH, HEIGHT, 1, WIDTH * 4, captured, 0)
        start = slot + self.HEADER
        for row in rows:
            line = b"".join(bytes((*rgb, 255)) * (WIDTH // COLUMNS) for rgb in row)
            block = line * (HEIGHT // ROWS)
            view[start : start + len(block)] = block
            start += len(block)
        struct.pack_into("<Q", view, slot, number)
        struct.pack_into("<Q", view, 24, number)

    def close(self):
        self.memory.close()
        self.memory.unlink()


def picture(seconds, exposure):
    """75% bars, a moving three-phase sweep and a black-to-white staircase."""
    rows = [[] for _ in range(ROWS)]
    for x in range(COLUMNS):
        bars = 7 - x * 8 // COLUMNS
        rgb = tuple(191 if bars & mask else 0 for mask in (2, 4, 1))
        rows[0].append(rgb)
        rows[1].append(rgb)
        for y in (2, 3):
            phase = x / COLUMNS + seconds / 4 + (y - 2) / 8
            rows[y].append(tuple(round(127 + 112 * math.sin(math.tau * (phase + c / 3))) for c in range(3)))
        rows[4].append((round(255 * x / (COLUMNS - 1)),) * 3)
    lut = [min(255, round(i * exposure)) for i in range(256)]
    return [[(lut[r], lut[g], lut[b]) for r, g, b in row] for row in rows]


def measure(rows):
    """Lightbox's RGB bins, band envelopes and Rec. 709 Cb/Cr, after gain."""
    tones = [[0] * BINS for _ in range(3)]
    wave = [[] for _ in range(3)]
    chroma = {}
    clipped = 0
    total = 0.0
    for row in rows:
        for r, g, b in row:
            clipped += max(r, g, b) == 255
            for channel, code in enumerate((r, g, b)):
                tones[channel][code * BINS // 256] += 1
            luma = 0.2126 * r + 0.7152 * g + 0.0722 * b
            total += luma
            # Coincident dots are opaque. Draw each once, keeping every cell
            # in the histogram and the exposure statistics.
            cb = round((b - luma) / (255 * 0.9278), 4)
            cr = round((r - luma) / (255 * 0.7874), 4)
            chroma[cb, cr] = None
    for channel in range(3):
        for band in (rows[:2], rows[2:4], rows[4:]):
            levels = [[round(pixel[channel] / 255, 4) for pixel in column] for column in zip(*band)]
            wave[channel].append({"low": list(map(min, levels)), "high": list(map(max, levels))})
    samples = sum(map(len, rows))
    points = [value for pair in chroma for value in pair]
    return dict(
        preview=[["#%02x%02x%02x" % rgb for rgb in row] for row in rows],
        tones=tones, waveform=wave, scope=points, samples=samples,
        luma=round(total / (samples * 255), 4), clipped=clipped / samples,
    )


def valid_index(value):
    # Integral Luau numbers may be serialized as either 1 or 1.0.
    return type(value) in (int, float) and 1 <= value <= 0x7FFFFFFF and int(value) == value


def valid_gain(value):
    return type(value) in (int, float) and 0.25 <= value <= 2


class Engine:
    def __init__(self, publish):
        self.publish = publish
        self.session = self.ring = None

    def stop(self):
        if self.ring:
            self.ring.close()
            self.ring = None
        if self.session is not None:
            self.publish(dict(session=self.session, running=False))
            self.session = None

    def receive(self, packet, now):
        if not isinstance(packet, dict):
            return
        sender, msg = packet.get("from"), packet.get("message")
        if not isinstance(msg, dict):
            return
        if sender in (OWNER, WATCH) and set(msg) == {"stop"}:
            if valid_index(msg["stop"]) and msg["stop"] == self.session:
                self.stop()
            return
        if sender == OWNER and set(msg) == {"start", "exposure"}:
            session = msg["start"]
            if not valid_index(session) or not valid_gain(msg["exposure"]):
                return
            self.stop()
            if sys.platform == "darwin":
                try:
                    self.ring = Ring()
                except (OSError, ImportError):
                    pass  # Fall back to the compact preview.
            self.rate = 24 if self.ring else READINGS
            self.session = session
            self.started = self.due = now
            self.deadline = now + LEASE
            self.number = self.missed = self.ack = 0
            self.exposure = msg["exposure"]
            return
        if not valid_index(msg.get("session")) or msg["session"] != self.session:
            return
        if sender == WATCH and set(msg) == {"session", "drawn"}:
            drawn = msg["drawn"]
            if valid_index(drawn) and self.ack < drawn <= self.number and now < self.deadline:
                self.ack = drawn
                self.deadline = now + LEASE
            return
        if sender == OWNER and set(msg) == {"session", "exposure"} and valid_gain(msg["exposure"]):
            self.exposure = msg["exposure"]

    def tick(self, now):
        """Wait indefinitely when idle. Skip missed deadlines instead of catching up."""
        if self.session is None:
            return None
        if now >= self.deadline:
            self.stop()
            return None
        if now >= self.due:
            lost = int((now - self.due) * self.rate)
            self.missed += lost
            self.due += (lost + 1) / self.rate
            captured = time.time_ns()
            elapsed = now - self.started
            rows = picture(elapsed, self.exposure)
            self.number += 1
            if self.ring:
                self.ring.write(self.number, rows, captured)
            if (self.number - 1) % (self.rate // READINGS) == 0:
                self.publish(dict(
                    session=self.session, running=True, exposure=self.exposure,
                    frame=self.number, late=self.missed, rate=self.rate,
                    fps=round((self.number - 1) / elapsed, 1) if self.number > 1 else None,
                    ring=self.ring.memory.name if self.ring else None,
                    width=WIDTH, height=HEIGHT, **measure(rows),
                ))
        return min(self.deadline, self.due)


def main():
    engine = Engine(lambda data: print(json.dumps(data, separators=(",", ":")), flush=True))
    pending = b""
    dropping = False
    try:
        while True:
            due = engine.tick(time.monotonic())
            timeout = None if due is None else max(0, due - time.monotonic())
            if not select.select([0], [], [], timeout)[0]:
                continue
            chunk = os.read(0, 4096)
            if not chunk:
                return
            lines = (pending + chunk).split(b"\n")
            pending = lines.pop()
            for line in lines:
                if not dropping and len(line) <= MAX_LINE:
                    try:
                        packet = json.loads(line)
                    except (ValueError, RecursionError):
                        continue
                    engine.receive(packet, time.monotonic())
                dropping = False
            if len(pending) > MAX_LINE:
                pending, dropping = b"", True
    finally:
        engine.stop()


if __name__ == "__main__":
    main()
