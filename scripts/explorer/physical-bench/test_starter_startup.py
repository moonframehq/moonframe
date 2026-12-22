"""Regression tests for the headless Starter benchmark."""

import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import starter_startup as bench


def trace():
    return [
        f"moonframe_startup stage={stage} ms={index * 1.25:.3f} wall_us=123"
        for index, (stage, _) in enumerate(bench.STAGES)
    ]


class StarterStartupTests(unittest.TestCase):
    def test_stage_deltas_are_per_trial(self):
        result = bench.stages("\n".join(["unrelated log", *trace()]))
        self.assertTrue(all(value == 1.25 for value in result.values()))
        self.assertIn("component_discovery", result)
        self.assertIn("component_rules", result)
        self.assertIn("mod_discovery", result)

    def test_invalid_profiles_fail_closed(self):
        marks = trace()
        backwards = marks.copy()
        backwards[
            -1
        ] = "moonframe_startup stage=workspace_load_done ms=0.000 wall_us=123"
        for lines in (
            marks[:-1],
            marks + marks[-1:],
            marks[::-1],
            backwards,
            marks + ["moonframe_startup broken"],
        ):
            with self.subTest(lines=lines):
                with self.assertRaises(ValueError):
                    bench.stages("\n".join(lines))

    def test_balanced_order_and_paired_deltas(self):
        calls = []
        # The first two samples are warm-ups. A large outlier in one
        # measured pair should survive in the tails.
        values = iter([800, 900, 10, 12, 17, 20, 30, 130, 38, 40])

        def run(binary):
            calls.append(binary)
            return {"open": next(values)}, {"same": True}

        result, _ = bench.run_pairs({"baseline": "A", "candidate": "B"}, 4, run)
        self.assertEqual("".join(calls), "BAABBAABBA")
        summary = result["summary_ms"]
        self.assertEqual(summary["baseline"]["open"]["p50"], 25)
        self.assertEqual(summary["candidate"]["open"]["p95"], 130)
        delta = summary["candidate_minus_baseline"]["open"]
        self.assertEqual(delta["p50"], 0)
        self.assertEqual(delta["p99"], 100)
        self.assertEqual(delta["n"], 4)

    def test_changed_work_aborts_even_during_warmup(self):
        with self.assertRaisesRegex(ValueError, "work changed"):
            bench.run_pairs(
                {"baseline": "A", "candidate": "B"},
                2,
                lambda binary: ({"open": 1}, {"work": binary}),
            )

    def test_changed_content_with_equal_counts_is_detected(self):
        work = {
            "catalogue": [["tabbed", "Tabs", "None", "rules"]],
            "mods": ["explorer"],
            "owners": ["shell", "explorer"],
            "views": 2,
            "nodes": "Files",
            "stylesheet": "merged rules",
        }
        original = {"cold": work, "warm": work}
        changed = copy.deepcopy(original)
        changed["warm"] = {**work, "nodes": "Other"}
        self.assertNotEqual(
            bench.work_signature(original),
            bench.work_signature(changed),
        )

        changed["warm"] = {**work, "stylesheet": "missing component rules"}
        self.assertNotEqual(
            bench.work_signature(original), bench.work_signature(changed)
        )
        del changed["warm"]["stylesheet"]
        with self.assertRaisesRegex(ValueError, "missing merged stylesheet"):
            bench.work_signature(changed)

    def test_empty_and_nonfinite_samples_are_rejected(self):
        for values in ([], [float("nan")], [float("inf")]):
            with self.assertRaises(ValueError):
                bench.distribution(values)


if __name__ == "__main__":
    unittest.main()
