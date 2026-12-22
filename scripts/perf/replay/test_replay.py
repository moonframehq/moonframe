"""Focused headless integration tests. Build the example first."""

import copy
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import replay

WORKER = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug/examples/perf_replay"


class ReplayTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.base = replay.run(WORKER, replay.scenario(), False, 2)

    def test_reuse_preserves_selection_and_edits(self):
        candidate = replay.run(WORKER, self.base["events"], True, 1, self.base["outputs"])
        self.assertTrue(replay.compare(self.base, candidate)["equivalent"])
        outputs = candidate["outputs"]
        edited = next(i for i, event in enumerate(candidate["events"]) if event.get("edit") == 9)
        self.assertEqual(outputs[edited]["selected"], "thread/9")
        self.assertIn("Note 9.1!", outputs[edited]["tree"])
        self.assertTrue(any(o["start"] == 9996 and o["selected"] == "thread/0"
                            for o in outputs))
        self.assertEqual(outputs[-1]["selected"], "thread/3")
        self.assertEqual(outputs[-1]["clicks"], sum(e["kind"] == "click"
                                                   for e in candidate["events"]))

    def test_worker_rejects_offscreen_click(self):
        with self.assertRaisesRegex(ValueError, "event 1 .*click target missing"):
            replay.run(WORKER, [self.base["events"][0], {"kind": "click", "id": 9900}], False, 1)

    def test_sequence_and_state_mismatch(self):
        candidate = copy.deepcopy(self.base)
        candidate["events"].reverse()
        with self.assertRaisesRegex(ValueError, "different event sequences"):
            replay.compare(self.base, candidate)
        candidate["events"].reverse()
        candidate["outputs"][2]["clicks"] += 1
        with self.assertRaisesRegex(ValueError, "event 2 .*clicks"):
            replay.compare(self.base, candidate)

    def test_render_regression_fails_cli_and_preserves_baseline(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp) / "base.json"
            output = Path(tmp) / "candidate.json"
            candidate = copy.deepcopy(self.base)
            candidate["outputs"][1]["tree"] += "extra"
            base.write_text(json.dumps(candidate))
            result = subprocess.run(
                [sys.executable, replay.__file__, "--json", "replay", base, output,
                 "--worker", WORKER, "--repeat", "1"], text=True, capture_output=True)
            self.assertEqual(result.returncode, 1)
            self.assertRegex(json.loads(result.stdout)["error"], "event 1 .*tree")
            self.assertFalse(output.exists())
            self.assertEqual(json.loads(base.read_text()), candidate)

    def test_incomplete_samples_are_rejected(self):
        report = copy.deepcopy(self.base)
        report["samples"][0].pop()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "partial.json"
            path.write_text(json.dumps(report))
            with self.assertRaisesRegex(ValueError, "incomplete sample"):
                replay.load(path)

    def test_nearest_rank_and_work_are_advisory(self):
        report = copy.deepcopy(self.base)
        report["samples"] = [
            [dict(ns=i * 1000, work=dict(reads=i, views=1)) for _ in report["events"]]
            for i in range(1, 21)
        ]
        result = replay.compare(self.base, report)
        self.assertTrue(result["equivalent"])
        self.assertEqual(result["after"]["scroll"],
                         dict(median_us=10.5, p95_us=19, reads=10.5, views=1))


if __name__ == "__main__":
    unittest.main()
