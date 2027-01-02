"""Check the published terminal comparison against its downloadable trial data."""
import csv
from html.parser import HTMLParser
import math
from pathlib import Path
from statistics import median
import unittest

TUI = Path(__file__).resolve().parents[1] / "site/lumen/tui"


class Comparison(HTMLParser):
    def __init__(self):
        super().__init__()
        self.rows = {}
        self.app = None
        self.cell = None

    def handle_starttag(self, tag, attrs):
        if tag == "tr":
            self.app = dict(attrs).get("data-app")
            if self.app:
                if self.app in self.rows:
                    raise ValueError(f"duplicate app: {self.app}")
                self.rows[self.app] = []
        elif tag == "td" and self.app:
            self.cell = ""

    def handle_data(self, data):
        if self.cell is not None:
            self.cell += data

    def handle_endtag(self, tag):
        if tag == "td" and self.cell is not None:
            self.rows[self.app].append(self.cell.strip())
            self.cell = None


class TerminalStudy(unittest.TestCase):
    def test_published_measurements(self):
        table = Comparison()
        table.feed((TUI / "index.html").read_text())
        with (TUI / "trials.csv").open(newline="") as source:
            trials = list(csv.DictReader(source))
        self.assertEqual(len(trials), 50)
        self.assertEqual(set(table.rows), {row["app"] for row in trials})
        for app, cells in table.rows.items():
            with self.subTest(app=app):
                runs = [row for row in trials if row["app"] == app]
                self.assertEqual(sorted(int(row["round"]) for row in runs), list(range(10)))
                keys = sorted(float(row[f"key_{i}_ms"]) for row in runs for i in range(16))
                p95 = keys[math.ceil(len(keys) * .95) - 1]
                startup = median(float(row["launch_ms"]) for row in runs)
                rss = median(float(row["rss_mib"]) for row in runs)
                self.assertEqual(cells, [f"{median(keys):.3f}", f"{p95:.3f}", f"{startup:.2f}", f"{rss:.2f}"])


if __name__ == "__main__":
    unittest.main()
