"""Protocol, lifecycle and image tests. No app, camera or external modules."""

import importlib.util
import json
from multiprocessing.shared_memory import SharedMemory
from pathlib import Path
import select
import struct
import subprocess
import sys
import unittest
from unittest.mock import patch


FOLDER = Path(__file__).resolve().parents[1] / "providers" / "signalbench"
spec = importlib.util.spec_from_file_location("engine", FOLDER / "engine.py")
engine = importlib.util.module_from_spec(spec)
spec.loader.exec_module(engine)
START = {"start": 27.0, "exposure": 1.0}


def packet(msg, sender=engine.OWNER):
    return {"from": sender, "message": msg}


class Signal(unittest.TestCase):
    def test_pixels_drive_every_scope(self):
        rows = [[(255, 0, 0), (0, 0, 0)] for _ in range(engine.ROWS)]
        result = engine.measure(rows)
        self.assertEqual(result["preview"][0], ["#ff0000", "#000000"])
        self.assertEqual(result["clipped"], 0.5)
        self.assertAlmostEqual(result["luma"], 0.2126 / 2)
        self.assertEqual(result["tones"][0][-1], engine.ROWS)
        self.assertEqual(result["tones"][1][0], result["samples"])
        self.assertEqual(result["waveform"][0][0]["low"], [1, 0])
        self.assertEqual(result["scope"], [-0.2291, 1, 0, 0])
        rows[2][1] = (0, 255, 0)
        result = engine.measure(rows)
        self.assertEqual(result["waveform"][1][1], {"low": [0, 0], "high": [0, 1]})

    def test_motion_exposure_and_clipping(self):
        low = engine.measure(engine.picture(0, 0.25))
        high = engine.measure(engine.picture(0, 2))
        moved = engine.measure(engine.picture(1, 2))
        for field in ("preview", "waveform", "scope", "tones"):
            self.assertNotEqual(low[field], high[field])
        self.assertNotEqual(moved["preview"], high["preview"])
        self.assertGreater(high["luma"], low["luma"])
        self.assertEqual(low["clipped"], 0)
        self.assertGreater(high["clipped"], 0)
        for channel in high["tones"]:
            self.assertEqual(sum(channel), high["samples"])

    def test_native_ring_matches_the_portable_preview_and_is_removed(self):
        published = []
        source = engine.Engine(published.append)
        self.addCleanup(source.stop)
        with patch.object(engine.sys, "platform", "darwin"):
            source.receive(packet(START), 0)
        source.tick(0)
        reading = published[-1]
        self.assertEqual(reading["rate"], 24)
        name = reading["ring"]
        self.assertRegex(name, "^mfsi_[0-9a-f]{12}$")
        memory = SharedMemory(name=name)
        try:
            header = struct.unpack_from("<8sI4xQQ", memory.buf)
            self.assertEqual(header, (b"MFRING1\0", 3, 64 + 640 * 360 * 4, 1))
            self.assertEqual(struct.unpack_from("<QIIII", memory.buf, 64), (1, 640, 360, 1, 2560))
            for y, row in enumerate(reading["preview"]):
                for x, color in enumerate(row):
                    at = 128 + (y * 72 * 640 + x * 20) * 4
                    self.assertEqual(memory.buf[at : at + 4].hex(), color[1:] + "ff")
        finally:
            memory.close()
        source.stop()
        with self.assertRaises(FileNotFoundError):
            SharedMemory(name=name)

    def test_exact_sender_and_closed_protocol(self):
        source = engine.Engine(self.fail)
        for sender in ("window-1#shown", "live-instruments", engine.WATCH, "other/" + engine.OWNER, ""):
            source.receive(packet(START, sender), 0)
        for bad in (None, [], True, "start", {"start": 1}, dict(START, command="/bin/sh"),
                    dict(START, start=True), dict(START, start=0), dict(START, start=1.5)):
            source.receive(packet(bad), 0)
        for gain in ("1", True, 0, -1, 2.01, float("inf"), float("nan")):
            source.receive(packet(dict(START, exposure=gain)), 0)
        self.assertIsNone(source.tick(0))

    def test_dropped_frames_replay_and_expiry(self):
        readings = []
        source = engine.Engine(readings.append)
        self.addCleanup(source.stop)
        with patch.object(engine.sys, "platform", "linux"):
            source.receive(packet(START), 0)
        source.tick(0)
        source.receive(packet({"session": 27, "drawn": 1}, engine.WATCH), 0.4)
        source.receive(packet({"session": 27, "exposure": 2}, "window-1#shown"), 0.4)
        source.receive(packet({"session": 26, "exposure": 2}), 0.4)
        source.tick(0.5)
        self.assertEqual(readings[-1]["exposure"], 1)
        self.assertEqual(readings[-1]["late"], 3)
        self.assertEqual(readings[-1]["frame"], 2)
        for sender, drawn in [(engine.OWNER, 2), (engine.WATCH, 1), (engine.WATCH, 9), ("evil", 2)]:
            source.receive(packet({"session": 27, "drawn": drawn}, sender), 0.85)
        source.receive(packet({"stop": 26}, engine.WATCH), 0.9)
        self.assertIsNotNone(source.tick(1))
        self.assertIsNone(source.tick(1.2))
        self.assertEqual(readings[-1], {"session": 27, "running": False})
        self.assertIsNone(source.tick(10))

    def test_real_process_idle_start_adjust_stop_and_eof(self):
        with subprocess.Popen(
            ["python3", "-I", "-S", "-B", "engine.py"], cwd=FOLDER,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
        ) as process:
            def send(msg, sender=engine.OWNER):
                process.stdin.write(json.dumps(packet(msg, sender)).encode() + b"\n")

            def receive():
                self.assertTrue(select.select([process.stdout], [], [], 3)[0])
                return json.loads(process.stdout.readline())

            try:
                process.stdin.write(b"junk\n" + b"X" * 5000 + b"\n")
                send(START, "window-7#shown")
                self.assertFalse(select.select([process.stdout], [], [], 0.15)[0])
                send(START)
                first = receive()
                self.assertEqual(first["frame"], 1)
                send({"session": 27, "exposure": 1.75})
                self.assertEqual(receive()["exposure"], 1.75)
                send({"stop": 27}, engine.WATCH)
                self.assertFalse(receive()["running"])
                self.assertFalse(select.select([process.stdout], [], [], 0.18)[0])
                send(START)
                self.assertTrue(receive()["running"])
                process.stdin.close()
                self.assertEqual(process.wait(timeout=3), 0)
            finally:
                if process.poll() is None:
                    process.kill()


if __name__ == "__main__":
    unittest.main()
