"""Synthetic reports and Metal events only. No launch, display or compiler needed."""

import copy
import unittest
from pathlib import Path
from unittest.mock import patch

import native_startup
import starter_startup
import startup_budget as budget
import startup_profile as profile


HASHES = {"baseline": "a" * 64, "candidate": "b" * 64}


def pairs(sample):
    return [{label: sample.copy() for label in budget.LABELS} for _ in range(10)]


def native():
    sample = dict(zip(budget.NATIVE, [10, 20, 21, 24, 40, 50, 60]))
    sample.update(idle_frames=0, idle_start_ms=4000, idle_duration_ms=6000)
    return {
        "workload": "minimal",
        "hardware": {"screen_locked": False, "displays": [{"active": True, "asleep": False}]},
        "minimal_sha256": "c" * 64,
        **{backend: {"binary_sha256": HASHES, "pairs": pairs(sample)}
           for backend in ("gpui", "rune")},
    }


def loader():
    return {
        "workload": "starter", "system": "test", "machine": "arm64",
        "starter_sha256": "c" * 64, "binary_sha256": HASHES,
        "work": {name: {"sha256": "d" * 64} for name in ("cold", "warm")},
        "timing": {"samples_ms": pairs({"open": 98, "launch_to_open_ack": 103, "reload": 40})},
    }


class BudgetTests(unittest.TestCase):
    def test_native_order_discards_warmups_and_preserves_pairs(self):
        calls = []

        def sample(backend, binary, probe, app, dest, observe_idle):
            self.assertTrue(observe_idle)
            calls.append(binary)
            return {"sample": len(calls)}

        with (
            patch.object(profile, "is_screen_locked", return_value=False),
            patch.object(profile, "run_trial", side_effect=sample),
            patch.object(native_startup.bench, "sha256_file", side_effect=lambda path: path * 64),
        ):
            result = native_startup.compare(
                "rune", {"baseline": "a", "candidate": "b"}, None, None, Path("."), 2
            )
        self.assertEqual("".join(calls), "baabba")
        self.assertEqual(result["pairs"][0]["candidate"]["sample"], 4)
        self.assertEqual(result["pairs"][1]["candidate"]["sample"], 5)

    def test_loader_is_never_physical_evidence(self):
        report = loader()
        self.assertEqual(budget.evaluate(report, loader=True)["failures"], [])
        with self.assertRaises(ValueError):
            budget.evaluate(report)

    def test_paired_median_and_independent_tail(self):
        report = loader()
        for pair in report["timing"]["samples_ms"]:
            pair["candidate"]["reload"] = 43
        report["timing"]["samples_ms"][0]["candidate"]["launch_to_open_ack"] = 200
        result = budget.evaluate(report, loader=True)
        self.assertIn("starter reload: paired median regression", result["failures"])
        self.assertIn("starter launch_to_open_ack: p95 regression", result["failures"])
        self.assertEqual(result["summary_ms"]["starter"]["candidate_minus_baseline"]["reload"]["p50"], 3)

    def test_minimal_signature_checks_action_before_comparing_work(self):
        node = ('ViewNode { local_message: true, list: None, semantic: None, reference: "e1", '
                'role: "button", name: "Tick 0", value: None, selected: false, disabled: false }')
        phase = {"stylesheet": "ok", "views": 1, "mods": [], "catalogue": [],
                 "owners": ["shell"], "nodes": node}
        result = {"cold": phase, "warm": phase}
        starter_startup.work_signature(result, minimal=True)
        for wrong in (node.replace("true", "false"), node.replace("false", "true"),
                      node.replace("Tick 0", "Tick 1")):
            with self.assertRaises(ValueError):
                starter_startup.work_signature({**result, "warm": {**phase, "nodes": wrong}}, True)

    def test_native_boundary_and_idle(self):
        report = native()
        self.assertFalse(budget.evaluate(report)["failures"])
        report["rune"]["pairs"][0]["candidate"]["idle_frames"] = 1
        for row in report["gpui"]["pairs"]:
            for sample in row.values():
                sample["first_positive_present_ms"] = 100
        errors = budget.evaluate(report)["failures"]
        self.assertTrue(any("rune" in e and "idle" in e for e in errors))
        self.assertTrue(any("gpui" in e and "p50" in e for e in errors))

    def test_partial_or_impossible_evidence_is_invalid(self):
        for key, value in (
            ("first_positive_present_ms", 0), ("first_positive_present_ms", None),
            ("first_positive_present_ms", float("nan")), ("first_usable_frame_ms", 61),
            ("first_gpu_commit_ms", float("inf")), ("control_ready_ms", True),
            ("idle_duration_ms", 5999), ("idle_start_ms", 3000), ("idle_frames", False),
        ):
            report = native()
            report["rune"]["pairs"][0]["baseline"][key] = value
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                budget.evaluate(report)
        for change in (
            lambda r: r.pop("gpui"),
            lambda r: r["gpui"]["pairs"].pop(),
            lambda r: r["rune"]["pairs"][0].pop("candidate"),
            lambda r: r["hardware"].update(screen_locked=True),
            lambda r: r["hardware"].update(displays=[]),
            lambda r: r["gpui"]["binary_sha256"].update(candidate=HASHES["baseline"]),
        ):
            report = copy.deepcopy(native())
            change(report)
            with self.assertRaises((ValueError, KeyError)):
                budget.evaluate(report)


class MetalTests(unittest.TestCase):
    def setUp(self):
        # Calibration offset +1 ms. Sequence order differs from scanout order.
        self.probe = {
            "calibrate": {"mono_mid_ns": 2_000_000, "media_ns": 1_000_000},
            "frames": {
                1: {"acquire_ns": 5_000_000, "commit_after_ns": 7_000_000, "presented_media_ns": 0},
                2: {"commit_after_ns": 12_000_000, "presented_media_ns": 20_000_000},
                3: {"acquire_ns": 8_000_000, "commit_before_ns": 9_000_000,
                    "commit_after_ns": 10_000_000, "presented_media_ns": 16_000_000,
                    "gpu_end_media_ns": 14_000_000, "status": 4},
            },
            "events": [("acquire", 1, 5_000_000, 10, 1), ("acquire", 3, 8_000_000, 11, 1)],
        }
        self.timeline = [
            {"stage": "workspace_load_done", "since_spawn_ms": 2},
            {"stage": "gpui_first_view_done", "since_spawn_ms": 3},
            {"stage": "startup_button_ready", "since_spawn_ms": 4},
            *profile.metal_stages(self.probe, 0),
        ]

    def sample(self):
        return profile.budget_sample("gpui", self.probe, self.timeline, 0,
                                     (4_000_000_000, 10_000_000_000))

    def test_unshown_commit_can_precede_control_readiness(self):
        # Sequence 1 commits at 7 ms without presentation. Sequence 3
        # commits at 10 ms and is the first drawable to reach the display.
        for mark in self.timeline:
            if mark["stage"] == "startup_button_ready":
                mark["since_spawn_ms"] = 8
        sample = self.sample()
        self.assertLess(sample["first_gpu_commit_ms"], sample["control_ready_ms"])
        report = native()
        report["gpui"]["pairs"] = pairs(sample)
        self.assertEqual(budget.evaluate(report)["failures"], [])

        for field in ("first_gpu_commit_ms", "control_ready_ms"):
            with self.subTest(field=field), self.assertRaises(ValueError):
                report["gpui"]["pairs"] = pairs({**sample, field: sample["shown_commit_ms"] + 1})
                budget.evaluate(report)

    def test_gpu_can_finish_before_commit_return_is_recorded(self):
        frame = self.probe["frames"][3]
        frame["commit_after_ns"] = 18_000_000
        sample = self.sample()
        self.assertEqual(sample["shown_commit_ms"], 18)
        self.assertEqual(sample["first_usable_frame_ms"], 15)
        report = native()
        report["gpui"]["pairs"] = pairs(sample)
        self.assertEqual(budget.evaluate(report)["failures"], [])

        # GPU completion must still follow the start of commit at 9 ms.
        frame["gpu_end_media_ns"] = 7_000_000
        with self.assertRaises(ValueError):
            self.sample()

    def test_first_positive_is_by_time_and_idle_is_deduplicated(self):
        self.probe["events"].extend([
            ("acquire", 4, 4_000_000_000, 10, 1),
            ("commit", 4, 4_000_000_001, 4_000_000_002, 0),
            ("presented", 4, 4_005_000_000, 10, 4_003_000_000),
            ("acquire", 5, 10_000_000_000, 12, 1),
        ])
        row = self.sample()
        self.assertEqual(row["first_gpu_commit_ms"], 7)
        self.assertEqual(row["shown_commit_ms"], 10)
        self.assertEqual(row["first_usable_frame_ms"], 15)
        self.assertEqual(row["first_positive_present_ms"], 17)
        self.assertEqual(row["idle_frames"], 1)

    def test_no_calibration_or_positive_time_no_presentation(self):
        for key in ("calibrate", "frames"):
            probe = copy.deepcopy(self.probe)
            if key == "calibrate":
                probe[key] = None
            else:
                probe[key] = {1: probe[key][1]}
            self.assertNotIn("first_positive_present", [s["stage"] for s in profile.metal_stages(probe, 0)])

    def test_missing_gpu_end_or_ambiguous_window_fails(self):
        frame = self.probe["frames"][3]
        for bad in ({"status": 5}, {"gpu_end_media_ns": 0}, {"gpu_end_media_ns": 30_000_000}):
            self.probe["frames"][3] = {**frame, **bad}
            with self.assertRaises(ValueError):
                self.sample()
        self.probe["frames"][3] = frame
        self.probe["events"].append(("acquire", 2, 8_000_000, 11, 2))
        with self.assertRaises(ValueError):
            self.sample()


if __name__ == "__main__":
    unittest.main()
