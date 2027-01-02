"""Check the published terminal comparison against its downloadable trial data."""
import csv
from html.parser import HTMLParser
import math
from pathlib import Path
from statistics import median
import unittest

TUI = Path(__file__).resolve().parents[1] / "site/lumen/tui"


class Comparison(HTMLParser):
    def __init__(self, table):
        super().__init__()
        self.rows = {}
        self.labels = {}
        self.table = table
        self.active = False
        self.app = None
        self.cell = None

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            self.active = dict(attrs).get("id") == self.table
        if not self.active:
            return
        if tag == "tr":
            self.app = dict(attrs).get("data-app")
            if self.app:
                if self.app in self.rows:
                    raise ValueError(f"duplicate app: {self.app}")
                self.rows[self.app] = []
        elif tag == "small" and self.app:
            self.labels[self.app] = ""
        elif tag == "td" and self.app:
            self.cell = ""

    def handle_data(self, data):
        if self.cell is not None:
            self.cell += data
        elif self.active and self.app in self.labels:
            self.labels[self.app] += data.strip()

    def handle_endtag(self, tag):
        if tag == "tr":
            self.app = None
        if tag == "td" and self.cell is not None:
            self.rows[self.app].append(self.cell.strip())
            self.cell = None


class TerminalStudy(unittest.TestCase):
    def test_published_measurements(self):
        table = Comparison("typing")
        table.feed((TUI / "index.html").read_text())
        with (TUI / "trials.csv").open(newline="") as source:
            trials = list(csv.DictReader(source))
        self.assertEqual(len(trials), 72)
        self.assertEqual(set(table.rows), {row["app"] for row in trials})
        for app, cells in table.rows.items():
            with self.subTest(app=app):
                runs = [row for row in trials if row["app"] == app]
                self.assertEqual(sorted(int(row["round"]) for row in runs), list(range(12)))
                keys = sorted(float(row[f"key_{i}_ms"]) for row in runs for i in range(16))
                p95 = keys[math.ceil(len(keys) * .95) - 1]
                startup = median(float(row["launch_ms"]) for row in runs)
                rss = median(float(row["rss_mib"]) for row in runs)
                self.assertEqual(cells, [f"{median(keys):.3f}", f"{p95:.3f}", f"{startup:.2f}", f"{rss:.2f}"])


    def test_shared_stream(self):
        table = Comparison("stream")
        table.feed((TUI / "index.html").read_text())
        with (TUI / "stream.csv").open(newline="") as source:
            records = list(csv.DictReader(source))
        with (TUI / "trials.csv").open(newline="") as source:
            apps = {row["app"] for row in csv.DictReader(source)}
        self.assertEqual(set(table.rows), apps)
        self.assertEqual(len(records), len(apps) * 6 * 3)
        for app, cells in table.rows.items():
            rows = [r for r in records if r["app"] == app]
            self.assertEqual([(int(r["round"]), int(r["turn"])) for r in rows],
                             [(n, turn) for n in range(6) for turn in (1, 2, 3)])
            for row in rows:
                self.assertTrue(0 < float(row["request_ms"]) < float(row["first_ms"]) < float(row["tail_ms"]))
                self.assertGreater(int(row["request_bytes"]), 0)
                self.assertEqual(int(row["title_calls"]), int(app == "codex" and row["turn"] == "1"))
                self.assertIn(row["tools"] + " tools", table.labels[app])
            self.assertEqual(cells, [f"{median(float(r[key]) for r in rows):.2f}"
                                     for key in ("first_ms", "tail_ms", "request_ms", "rss_mib")])

    def test_paging(self):
        table = Comparison("paging")
        table.feed((TUI / "index.html").read_text())
        with (TUI / "resume.csv").open(newline="") as source:
            records = list(csv.DictReader(source))
        with (TUI / "trials.csv").open(newline="") as source:
            apps = {row["app"] for row in csv.DictReader(source)}
        self.assertEqual(set(table.rows), apps)
        self.assertEqual(len(records), len(apps) * 6 * 17)
        for app, cells in table.rows.items():
            pages, starts, shifts, memory = [], [], [], []
            for n in range(6):
                rows = [r for r in records if r["app"] == app and int(r["round"]) == n]
                self.assertEqual([r["action"] for r in rows], ["open"] + ["up"] * 8 + ["down"] * 8)
                self.assertEqual(int(rows[0]["last"]), 9999)
                self.assertEqual(int(rows[-1]["last"]), 9999)
                starts.append(float(rows[0]["ms"]))
                memory.append(float(rows[0]["rss_mib"]))
                for i, row in enumerate(rows):
                    self.assertEqual(int(row["step"]), i)
                    self.assertGreaterEqual(int(row["last"]) - int(row["first"]) + 1, 8)
                    if i:
                        delta = int(row["first"]) - int(rows[i-1]["first"])
                        self.assertGreater(delta if i > 8 else -delta, 0)
                        shifts.append(abs(delta))
                        pages.append(float(row["ms"]))
            p95 = sorted(pages)[math.ceil(len(pages) * .95) - 1]
            self.assertEqual(cells, [f"{median(pages):.3f}", f"{p95:.3f}", f"{median(starts):.2f}",
                                     f"{median(memory):.2f}"])
            self.assertEqual(table.labels[app], f"{median(shifts):g} rows")


if __name__ == "__main__":
    unittest.main()
