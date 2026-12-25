#!/usr/bin/env python3
"""Tests for Cabinet's media provider: header readers, safety rules, the
open/scrub flow with a stubbed ffmpeg layer. Run: python3 -B test_media.py"""

import io
import json
import os
import struct
import sys
import tarfile
import tempfile
import time
import unittest
import wave
import zipfile

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import media  # noqa: E402
import media_info as mi  # noqa: E402
import media_tools as tools  # noqa: E402


def png(w, h):
    return b"\x89PNG\r\n\x1a\n" + struct.pack(">I", 13) + b"IHDR" + struct.pack(">II", w, h) + b"\x08\x02\0\0\0"


def jpeg(w, h):
    return b"\xff\xd8\xff\xe0" + struct.pack(">H", 4) + b"JF" + b"\xff\xc0" + struct.pack(">HBHHB", 11, 8, h, w, 3)


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def write(self, name, data):
        path = os.path.realpath(os.path.join(self.tmp.name, name))
        with open(path, "wb") as f:
            f.write(data)
        return path


class TestInfo(Base):
    def test_kinds(self):
        self.assertEqual(mi.kind_of("/a/B.MP4"), "video")
        self.assertEqual(mi.kind_of("/a/x.pdf"), "pdf")
        self.assertEqual(mi.kind_of("/a/x.zip"), "archive")
        self.assertEqual(mi.kind_of("/a/x.md"), "markdown")
        self.assertEqual(mi.kind_of("/a/x.unknown"), "other")

    def test_image_sizes(self):
        self.assertEqual(mi.image_size(self.write("a.png", png(30, 20))), (30, 20))
        self.assertEqual(mi.image_size(self.write("a.jpg", jpeg(64, 48))), (64, 48))
        self.assertEqual(mi.image_size(self.write("a.gif", b"GIF89a" + struct.pack("<HH", 7, 9) + b"\0" * 20)), (7, 9))
        self.assertIsNone(mi.image_size(self.write("bad.png", b"junk")))

    def test_pdf_pages(self):
        pdf = self.write("a.pdf", b"%PDF-1.7\n1 0 obj << /Type /Pages /Kids [] /Count 12 >> endobj\n")
        self.assertEqual(mi.pdf_pages(pdf), 12)
        self.assertEqual(mi.pdf_version(pdf), "1.7")
        self.assertIsNone(mi.pdf_pages(self.write("b.pdf", b"%PDF-1.5\nstream")))

    def test_wav_peaks(self):
        path = os.path.join(self.tmp.name, "t.wav")
        with wave.open(path, "wb") as w:
            w.setnchannels(1), w.setsampwidth(2), w.setframerate(8000)
            w.writeframes(b"".join(struct.pack("<h", 0 if i < 4000 else 16384) for i in range(8000)))
        peaks, seconds = mi.wav_peaks(path, 8)
        self.assertAlmostEqual(seconds, 1.0)
        self.assertEqual(peaks[0], 0.0)
        self.assertAlmostEqual(peaks[-1], 0.5, places=2)

    def test_pcm_peaks(self):
        peaks = mi.pcm_peaks(struct.pack("<4h", 0, 0, -32768, 100), 2)
        self.assertEqual(peaks, [0.0, 1.0])
        self.assertEqual(mi.pcm_peaks(b"", 3), [0.0] * 3)

    def test_zip_and_tar_listing_is_bounded(self):
        path = os.path.join(self.tmp.name, "a.zip")
        with zipfile.ZipFile(path, "w") as z:
            for i in range(mi.MAX_ENTRIES + 5):
                z.writestr(f"f{i}.txt", "x")
        entries, total = mi.archive_entries(path)
        self.assertEqual(total, mi.MAX_ENTRIES + 5)
        self.assertEqual(len(entries), mi.MAX_ENTRIES)
        tpath = os.path.join(self.tmp.name, "a.tar")
        with tarfile.open(tpath, "w") as t:
            info = tarfile.TarInfo("d/x")
            info.size = 2
            t.addfile(info, io.BytesIO(b"hi"))
        self.assertEqual(mi.archive_entries(tpath)[0][0]["name"], "d/x")
        self.assertIsNone(mi.archive_entries(self.write("n.zip", b"nope")))

    def test_font_names(self):
        name = "Demo".encode("utf-16-be")
        table = struct.pack(">HHH", 0, 1, 18) + struct.pack(">HHHHHH", 3, 1, 0x409, 1, len(name), 0) + name
        maxp = struct.pack(">IH", 0x5000, 42)
        head = b"\x00\x01\x00\x00" + struct.pack(">HHHH", 2, 0, 0, 0)
        base = 12 + 32
        recs = struct.pack(">4sIII", b"maxp", 0, base, len(maxp)) + struct.pack(">4sIII", b"name", 0, base + 6, len(table))
        font = self.write("a.ttf", head + recs + maxp + table)
        info = mi.font_info(font)
        self.assertEqual((info["family"], info["glyphs"], info["format"]), ("Demo", 42, "TrueType"))
        self.assertIsNone(mi.font_info(self.write("b.ttf", b"x" * 40)))

    def test_text(self):
        text, truncated, lines = mi.read_text(self.write("a.py", b"a\nb\n"))
        self.assertEqual((text, truncated, lines), ("a\nb\n", False, 2))
        _, truncated, _ = mi.read_text(self.write("big.txt", b"x" * 100), limit=10)
        self.assertTrue(truncated)
        self.assertIsNone(mi.read_text(self.write("bin.txt", b"a\0b")))


class TestSafety(Base):
    def test_valid_path(self):
        f = self.write("a.txt", b"x")
        self.assertEqual(media.valid_path(f), f)
        for bad in ("relative.txt", "", None, 5, "/a\0b", self.tmp.name, "/nonexistent/x"):
            self.assertIsNone(media.valid_path(bad))

    def test_preview_tracks_the_selected_link_and_its_target(self):
        target = self.write("target.txt", b"preview")
        link = os.path.join(self.tmp.name, "different-name")
        os.symlink(target, link)
        readings = []
        state = media.State(readings.append)
        state.handle({"open": link})
        self.assertEqual(readings[-1]["requested_path"], link)
        self.assertEqual(readings[-1]["path"], target)
        self.assertEqual(readings[-1]["text"], "preview")
        os.unlink(target)
        state.handle({"open": link})
        self.assertEqual(readings[-1]["state"], "error")
        self.assertEqual(readings[-1]["path"], link)

    def test_fifo_refused(self):
        fifo = os.path.join(self.tmp.name, "pipe")
        os.mkfifo(fifo)
        self.assertIsNone(media.valid_path(fifo))

    def test_bucket_time(self):
        self.assertEqual(media.bucket_time(0, 24.0), (0.5, 0))
        self.assertEqual(media.bucket_time(2, 24.0)[1], media.BUCKETS - 1)
        self.assertEqual(media.bucket_time(-1, 24.0)[1], 0)
        self.assertEqual(media.bucket_time(0.5, 24.0)[1], media.BUCKETS // 2)

    def test_tools_use_fixed_argv(self):
        seen = []
        original = tools.run
        tools.run = lambda argv, limit=0: seen.append(argv) or None
        self.addCleanup(setattr, tools, "run", original)
        original_find = tools.find
        tools.find = lambda name: "/bin/" + name
        self.addCleanup(setattr, tools, "find", original_find)
        f = self.write("-evil name.mp4", b"x")
        tools.frame(f, 1.0)
        self.assertEqual(seen[0][-1], "-")
        self.assertIn(f, seen[0])
        self.assertTrue(os.path.isabs(f))  # an absolute path never reads as an option
        self.assertNotIn("sh", [os.path.basename(a) for a in seen[0]])


class TestFlow(Base):
    def setUp(self):
        super().setUp()
        self.out = []
        self.state = media.State(self.out.append)
        self.orig = (tools.probe, tools.frame, tools.audio_pcm, tools.pdf_page_image)
        tools.probe = lambda path: {"duration": 60.0, "video": "h264", "width": 640, "height": 360}
        tools.frame = lambda path, s: f"/cache/{s}.jpg"
        tools.audio_pcm = lambda path: struct.pack("<4h", 0, 3000, 0, 100)
        tools.pdf_page_image = lambda path: "/cache/p.png"
        self.addCleanup(lambda: setattr_all(tools, self.orig))
        threading_start(self.state)

    def wait(self, check):
        for _ in range(200):
            if check():
                return
            time.sleep(0.01)
        self.fail(f"timed out: {self.out[-1:]}")

    def test_open_text_is_immediate(self):
        f = self.write("a.md", b"# hi\n")
        self.state.handle({"open": f})
        last = self.out[-1]
        self.assertEqual((last["kind"], last["state"], last["text"]), ("markdown", "showing", "# hi\n"))
        self.assertFalse(last["slow"])
        self.assertEqual(len(self.out), 1)

    def test_video_probe_then_scrub_latest_wins(self):
        f = self.write("a.mp4", b"x")
        self.state.handle({"open": f})
        self.assertTrue(self.out[-1]["slow"])
        self.wait(lambda: self.out[-1].get("duration") == 60.0)
        self.assertNotIn("frame", self.out[-1])
        self.state.handle({"scrub": {"path": f, "at": 0.99}})
        self.wait(lambda: "frame" in self.out[-1])
        self.assertEqual(self.out[-1]["frame"]["index"], media.BUCKETS - 1)
        self.assertIn(["Duration", "1:00"], self.out[-1]["rows"])

    def test_scrub_ignored_for_wrong_file_or_close(self):
        f = self.write("a.mp4", b"x")
        self.state.handle({"open": f})
        self.wait(lambda: "duration" in self.out[-1])
        n = len(self.out)
        self.state.handle({"scrub": {"path": "/other", "at": 0.5}})
        self.state.handle({"scrub": {"path": f, "at": "x"}})
        time.sleep(0.1)
        self.assertEqual(len(self.out), n)
        self.state.handle("close")
        self.assertEqual(self.out[-1]["state"], "idle")
        self.state.handle({"scrub": {"path": f, "at": 0.5}})
        time.sleep(0.1)
        self.assertEqual(self.out[-1]["state"], "idle")

    def test_audio_peaks_and_pdf_page(self):
        a = self.write("a.mp3", b"x")
        self.state.handle({"open": a})
        self.wait(lambda: "peaks" in self.out[-1])
        self.assertEqual(len(self.out[-1]["peaks"]), 96)
        p = self.write("a.pdf", b"%PDF-1.4 /Type /Pages /Count 3")
        self.state.handle({"open": p})
        self.wait(lambda: "page_image" in self.out[-1])
        self.assertIn(["Pages", "3"], self.out[-1]["rows"])

    def test_unreadable_and_missing(self):
        self.state.handle({"open": "/nonexistent"})
        self.assertEqual(self.out[-1]["state"], "error")
        self.state.handle({"open": self.write("bad.zip", b"nope")})
        self.assertEqual(self.out[-1]["state"], "error")
        self.state.handle({"open": self.write("bin.py", b"\0\0")})
        self.assertEqual(self.out[-1]["error"], "Binary file")

    def test_missing_tools_reported_not_claimed(self):
        tools.probe = lambda path: {}
        f = self.write("a.mp4", b"x")
        self.state.handle({"open": f})
        self.wait(lambda: "note" in self.out[-1])
        self.assertNotIn("duration", self.out[-1])
        self.state.handle({"scrub": {"path": f, "at": 0.5}})
        time.sleep(0.1)
        self.assertNotIn("frame", self.out[-1])

    def test_stale_result_dropped_after_new_open(self):
        tools.probe = lambda path: (time.sleep(0.2), {"duration": 9.0})[1]
        self.state.handle({"open": self.write("a.mp4", b"x")})
        self.state.handle({"open": self.write("b.txt", b"hello")})
        time.sleep(0.4)
        self.assertEqual(self.out[-1]["kind"], "code")
        self.assertNotIn("duration", self.out[-1])

    def test_snapshot_is_json(self):
        self.state.handle({"open": self.write("a.py", b"x=1")})
        json.dumps(self.out[-1])


def setattr_all(module, saved):
    module.probe, module.frame, module.audio_pcm, module.pdf_page_image = saved


def threading_start(state):
    import threading

    threading.Thread(target=state.work, daemon=True).start()


if __name__ == "__main__":
    unittest.main()
