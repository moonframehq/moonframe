"""Negative controls for the evidence reader. No native results are fabricated."""

import json
import unittest

from run import DONE, PREFIX, Evidence, UNKNOWN, validate_row


def sample():
    # One parser fixture can never satisfy the matrix.
    return {
        "host": "GPUI",
        "dark": False,
        "locale": "fr",
        "width": 239,
        "stage": "undone",
        "minimum": 240,
        "shown": False,
        "drawn_size": False,
        "selection": "docs/notes.txt",
        "open": ["docs", "tests"],
        "filter": "Filtrer les fichiers",
        "focused_textbox": "Filtrer les fichiers",
        "accessible_button": "docs/notes.txt",
    }


class EvidenceTests(unittest.TestCase):
    def test_successful_zero_test_run_is_missing_evidence(self):
        evidence = Evidence()
        evidence.consume("Rune", "test result: ok. 0 passed; 0 failed")
        report = evidence.report()
        self.assertEqual(report["headless"], "fail")
        self.assertTrue(any("missing checkpoint" in x for x in report["errors"]))
        self.assertTrue(any("keyboard proof" in x for x in report["errors"]))

    def test_each_regression_is_rejected(self):
        for field, bad in {
            "minimum": 232,
            "selection": "main.rs",
            "open": ["docs"],
            "drawn_size": True,
            "shown": True,
            "filter": "Filter visible files",
            "focused_textbox": "",
            "accessible_button": "main.rs",
            "dark": 0,
            "width": 239.0,
        }.items():
            with self.subTest(field=field):
                row = sample()
                row[field] = bad
                with self.assertRaises(ValueError):
                    validate_row(row)

    def test_missing_false_value_is_not_a_negative_observation(self):
        row = sample()
        del row["shown"]
        with self.assertRaises(ValueError):
            validate_row(row)

    def test_duplicate_and_wrong_host_are_rejected(self):
        evidence = Evidence()
        line = PREFIX + json.dumps(sample())
        evidence.consume("GPUI", line + "\n" + line)
        evidence.consume("Rune", line)
        self.assertTrue(any("duplicate" in x for x in evidence.errors))
        self.assertTrue(any("another host" in x for x in evidence.errors))

    def test_finished_session_cannot_supply_late_rows(self):
        evidence = Evidence()
        row = sample()
        evidence.consume("GPUI", DONE + json.dumps(row))
        evidence.consume("GPUI", PREFIX + json.dumps(row))
        self.assertTrue(any("after completion" in x for x in evidence.errors))
        self.assertEqual(evidence.report()["headless"], "fail")

    def test_corrupt_output_is_not_ignored(self):
        evidence = Evidence()
        evidence.consume("GPUI", PREFIX + "{")
        self.assertTrue(evidence.errors)

    def test_native_boundaries_stay_unknown(self):
        report = Evidence().report()
        self.assertEqual(report["outside_headless_scope"], UNKNOWN)
        self.assertTrue(all(value == "unknown" for value in UNKNOWN.values()))


if __name__ == "__main__":
    unittest.main()
