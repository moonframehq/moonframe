"""Offline regressions over copies of the real Desktop campaigns."""

from contextlib import contextmanager
import csv
import io
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

from desktop_report import HERE, RAW, read, report as legacy
from frame_probe import distribution, report


class FrameProbe(unittest.TestCase):
    def test_archive(self):
        rows = report(RAW.parent)
        table = {row[:3]: row[3:] for row in rows}
        self.assertEqual(len(table), len(rows))
        for host, first, near, wakes in [
            ("gpui", (41.121, 53.058, 53.772), (41.121, 53.058, 53.772), 15),
            ("rune", (31.923, 43.125, 67.869), (352.991, 373.945, 379.639), 12.5),
        ]:
            arm = host + "-active-blocked"
            for key, expected in (("first", first), ("near", near)):
                metric = f"post_to_{key}_pixel"
                self.assertEqual(table[arm, "warm", metric], ("ms", 32, *expected, 32, "observed"))
                self.assertEqual(table[arm, "first_click", metric][1], 4)
            self.assertEqual(table[arm, "idle", "interrupt_wakes"][1:3], (4, wakes))
            for metric in ("input_to_draw", "input_to_presentation"):
                self.assertEqual(table[arm, "warm", metric],
                                 ("ms", "", "", "", "", "", "unavailable"))
            peer = host + "-peer-blocked"
            self.assertEqual(table[peer, "covered", "after_ack"][-1], "waiting")
            self.assertEqual(table[peer, "covered", "hidden_redraws"][-1], "unavailable")
            self.assertEqual(table[peer, "reveal", "display"], ("state", 2, "", "", "", "", "done"))
            self.assertEqual(table[peer, "warm", "post_to_first_pixel"][1], 5)

    def test_legacy_csv(self):
        output = io.StringIO()
        csv.writer(output, lineterminator="\n").writerows(legacy(RAW))
        self.assertEqual(output.getvalue(), (HERE / "summary.csv").read_text().split("\n", 1)[1])

    def test_budget_is_strict_and_counts_have_no_budget(self):
        values = [8.331, 8.329, 8.330]
        self.assertEqual(distribution("a", "warm", "first", values)[5:9], (8.33, 8.331, 8.331, 1))
        self.assertEqual(distribution("a", "idle", "wakes", [15], "count")[8], "")

    def campaign(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        for name in ("desktop", "desktop-reveal"):
            shutil.copytree(RAW.parent / name, root / name)
        return root

    @contextmanager
    def reject(self, root, relative, reason):
        with self.subTest(reason=reason):
            rows = read(RAW.parent / relative)
            yield rows
            (root / relative).write_text("".join(json.dumps(r) + "\n" for r in rows))
            with self.assertRaisesRegex(ValueError, reason):
                report(root)

    def test_bad_provider_samples(self):
        root = self.campaign()

        def reject(reason):
            return self.reject(root, "desktop/block0.jsonl", reason)

        with reject("missing clicks") as rows:
            rows[2]["traces"].pop()
        with reject("stale reference") as rows:
            trace = rows[2]["traces"][0]
            trace["frames"][0][0] = trace["post"] - 50_001
        with reject("only stale replies") as rows:
            for request in rows[2]["traces"][0]["requests"]:
                request[3] = True
        with reject("invalid idle samples") as rows:
            rows[2]["idle"]["complete_us"].reverse()
        with reject("invalid idle counters") as rows:
            rows[2]["idle"]["after"]["interrupt"] = 0
        with reject("incomplete transition") as rows:
            del rows[2]["traces"][0]["frames"][2:]
        with reject("reused PID") as rows:
            rows[2]["worker"] = rows[0]["pid"]
        with reject("build changed") as rows:
            rows[2]["sha256"] = "0" * 64
        with reject("wrong request count") as rows:
            rows[2]["traces"][0]["requests"].pop()
        with reject("missing or invalid frames") as rows:
            rows[2]["traces"][0]["frames"] = []
        with reject("wrong launch") as rows:
            rows[2]["gate"][1] = rows[3]["start"]

    def test_bad_reveal(self):
        root = self.campaign()

        def reject(reason):
            return self.reject(root, "desktop-reveal/paired.jsonl", reason)

        with reject("wrong display owner") as rows:
            rows[-1]["reveal"]["samples"][0][2] += 1
        with reject("missing display observation") as rows:
            rows[-1]["reveal"]["samples"].pop()
        with reject("display not yellow") as rows:
            rows[-1]["reveal"]["samples"][-1][3:] = [0, 0, 255]
        with reject("wrong reveal arm") as rows:
            rows[-1]["blocked"] = False
        with reject("missing or extra reveal launch") as rows:
            rows.pop()

    def test_no_partial_csv_on_late_error(self):
        root = self.campaign()
        path = root / "desktop-reveal/paired.jsonl"
        rows = read(path)
        del rows[-1]["reveal"]
        path.write_text("".join(json.dumps(r) + "\n" for r in rows))
        result = subprocess.run([sys.executable, "-B", HERE / "frame_probe.py", "--raw", root],
                                text=True, capture_output=True)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, "")
        self.assertIn("invalid campaign", result.stderr)
        self.assertIn("'reveal'", result.stderr)


if __name__ == "__main__":
    unittest.main()
