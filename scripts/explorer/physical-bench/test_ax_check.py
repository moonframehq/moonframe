#!/usr/bin/env python3
"""Unit tests for run_ax_check.summarize and validate_summary."""

from __future__ import annotations

import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run_ax_check as ax


def passing_probe_result() -> dict:
    def focus_row(step: str, role: str, value: str | None = None) -> dict:
        row = {
            "step": step,
            "system": role,
            "app": role,
            "systemFocused": True,
            "appFocused": True,
        }
        if value is not None:
            row["appValue"] = value
        return row

    def scan_row(step: str, role: str, value: str, texts: list[str] | None = None) -> dict:
        return {
            "step": step,
            "fields": [{"role": role, "value": value, "focused": True}],
            "texts": texts or [],
        }

    return {
        "backend": "rune",
        "probe_exit": 0,
        "stderr": "",
        "rows": [
            focus_row("search-clicked-focus", "AXTextField"),
            focus_row("search-typed-focus", "AXTextField", "b"),
            scan_row("search-typed-scan", "AXTextField", "b"),
            focus_row("search-deadkey-committed-focus", "AXTextField", "b\u00e9"),
            scan_row("search-deadkey-committed-scan", "AXTextField", "b\u00e9"),
            focus_row("draft-clicked-focus", "AXTextArea"),
            scan_row("draft-bc-scan", "AXTextArea", "bc"),
            focus_row("after-reject-focus", "AXTextArea", "bc"),
            scan_row("after-reject-typed-scan", "AXTextArea", "bcd"),
            focus_row("after-approve-reload-focus", "AXTextArea", "bcd"),
            scan_row(
                "after-approve-typed-scan",
                "AXTextArea",
                "bcdg",
                ["240 px (stacked)"],
            ),
            focus_row("after-undo-reload-focus", "AXTextArea", "bcdg"),
            scan_row(
                "after-undo-typed-scan",
                "AXTextArea",
                "bcdgb",
                ["stage: undone", "240 px"],
            ),
        ],
    }


class RunAxCheckTests(unittest.TestCase):
    def test_passing_probe_result_summarizes_and_validates_cleanly(self):
        summary = ax.summarize(passing_probe_result())
        self.assertEqual(ax.validate_summary(summary), [])
        self.assertEqual(summary["final_stage_text"], "stage: undone")

    def test_wrong_focus_role_or_unfocused_flag_is_reported(self):
        bad_role = passing_probe_result()
        for row in bad_role["rows"]:
            if row["step"] == "after-reject-focus":
                row["system"] = "AXWindow"
                row["appFocused"] = False
        errors = ax.validate_summary(ax.summarize(bad_role))
        self.assertTrue(any("after_reject_focus.system='AXWindow'" in e for e in errors), errors)
        self.assertTrue(any("after_reject_focus.appFocused=False" in e for e in errors), errors)

    def test_nonzero_probe_exit_or_missing_text_change_fails_validation(self):
        bad = copy.deepcopy(passing_probe_result())
        bad["probe_exit"] = 1
        for row in bad["rows"]:
            if row["step"] == "after-approve-typed-scan":
                row["fields"][0]["value"] = "bcd"
                row["texts"] = ["240 px"]
        errors = ax.validate_summary(ax.summarize(bad))
        self.assertTrue(any("probe_exit=1" in e for e in errors), errors)
        self.assertTrue(any("after_approve_typed_field.value='bcd'" in e for e in errors), errors)
        self.assertTrue(any("after_approve_stacked" in e for e in errors), errors)


if __name__ == "__main__":
    unittest.main()
