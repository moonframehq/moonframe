"""Read XDamage-driven framebuffer snapshots and locate new glyphs with OCR."""
import collections
import ctypes as c
from pathlib import Path
import subprocess
import threading
import time
from PIL import Image, ImageOps

HERE = Path(__file__).resolve().parent
WIDTH, HEIGHT = 1280, 900
now = time.monotonic_ns


class Frames:
    def __init__(self, env):
        self.api = c.CDLL(str(HERE / "display.so"))
        if not self.api.open_display(env['DISPLAY'].encode(), WIDTH, HEIGHT):
            raise RuntimeError("private display unavailable")
        self.ring = collections.deque(maxlen=85)
        self.timestamps = []
        self.env = dict(env, OMP_THREAD_LIMIT="1")
        self.stop = False
        self.worker = threading.Thread(target=self.observe, daemon=True)
        self.worker.start()

    def observe(self):
        data = c.create_string_buffer(WIDTH * HEIGHT * 4)
        times = (c.c_uint64 * 2)()
        while not self.stop:
            if self.api.next_frame(data, times):
                frame = Image.frombytes("RGB", (WIDTH, HEIGHT), data.raw, "raw", "BGRX")
                self.timestamps.append(times[1])
                self.ring.append((times[0], times[1], frame))

    def close(self):
        self.stop = True
        self.worker.join()
        self.api.close_display()

    def count(self, a, b):
        return sum(a <= n < b for n in self.timestamps)

    def grab(self):
        if not self.ring:
            raise RuntimeError("No XDamage captures")
        return self.ring[-1]

    def words(self, frame=None, mode=11):
        if frame is None:
            frame = self.grab()[2]
        ox, oy, x1, y1 = frame.getbbox() or (0, 0, WIDTH, HEIGHT)
        mono = frame.crop((ox, oy, x1, y1)).convert('L')
        if mono.getpixel((mono.width // 2, mono.height // 2)) < 100:
            mono = ImageOps.invert(mono)
        enlarged = mono.resize((mono.width*2, mono.height*2), Image.Resampling.BICUBIC)
        data = f"P5\n{enlarged.width} {enlarged.height}\n255\n".encode() + enlarged.tobytes()
        text = subprocess.run(["/usr/bin/tesseract", "stdin", "stdout", "--psm", str(mode), "tsv"],
                              input=data, capture_output=True, check=True, env=self.env, timeout=30).stdout.decode()
        words = []
        for line in text.splitlines()[1:]:
            parts = line.split("\t", 11)
            if len(parts) < 12 or not parts[11].strip():
                continue
            x, y, w, h = map(int, parts[6:10])
            words.append((parts[11], (ox + x // 2, oy + y // 2, ox + (x + w + 1) // 2, oy + (y + h + 1) // 2)))
        return words

    def confirm(self, marker, sent, before, picture, timeout=35):
        """OCR a recent image, then find the first identical glyph rectangle.
        Reject old matches, expired history, absent frames and partial text."""
        end = time.monotonic() + timeout
        last = 0
        while time.monotonic() < end:
            _, at, image = self.grab()
            if at <= max(sent, last):
                time.sleep(0.02)
                continue
            last = at
            history = self.ring.copy()
            words = self.words(image)
            found = [box for word, box in words if marker.lower() == word.strip(".,!").lower()]
            if not found:
                time.sleep(0.05)
                continue
            if len(found) != 1:
                raise RuntimeError(f"Ambiguous marker {marker}: {found}")
            box = found[0]
            ink = image.crop(box).tobytes()
            if before.crop(box).tobytes() == ink or history[0][1] >= sent:
                raise RuntimeError("Marker already present or frame history expired")
            matches = [(a, b, i) for a, b, i in history if a >= sent and b <= at and i.crop(box).tobytes() == ink]
            if not matches:
                raise RuntimeError("No matching frame strictly after send")
            start, visible, first = matches[0]
            first.save(picture)
            return dict(marker=marker, bbox=box, sent_ns=sent, capture_start_ns=start,
                        captured_ns=visible, confirmed_ns=now(),
                        first_ms=round((visible - sent) / 1e6, 3),
                        read_ms=round((visible - start) / 1e6, 3),
                        damage_captures=self.count(sent, visible + 1))
        raise RuntimeError(f"Could not recognize {marker} in the gated reply")
