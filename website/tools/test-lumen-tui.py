"""Check the published terminal comparison against its downloadable trial data."""
import csv
import gzip
from html.parser import HTMLParser
import json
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
    def test_shared_roster(self):
        with (TUI / "trials.csv").open(newline="") as source:
            apps = {row["app"] for row in csv.DictReader(source)}
        self.assertIn("copilot", apps)
        config = json.loads((TUI.parent / "study/summary.json").read_text())["config"]
        self.assertTrue(set(config["agents"]) <= {"lumen" if app == "lm" else app for app in apps})
        for name in ("typing", "paging", "burst", "stream", "chats"):
            table = Comparison(name)
            table.feed((TUI.parent / "index.html").read_text())
            self.assertEqual({"lm" if app == "lumen" else app for app in table.rows}, apps, name)

    def test_helper(self):
        table = Comparison("chats")
        table.feed((TUI.parent / "index.html").read_text())
        with gzip.open(TUI / "harness.jsonl.gz", "rt") as source:
            records = [json.loads(line) for line in source]
        order = list(dict.fromkeys(r["app"] for r in records))
        self.assertEqual(set(table.rows), set(order))
        self.assertEqual(len(records), len(order)**2)
        config = json.loads((TUI.parent / "study/summary.json").read_text())["config"]
        self.assertEqual({r["helper_sha256_prefix"] for r in records}, {config["helper_sha256"][:16]})
        for i, row in enumerate(records):
            n, pos = divmod(i, len(order))
            self.assertEqual(row["round"], n)
            self.assertEqual(row["app"], order[(pos + n) % len(order)])
            self.assertFalse(row["resources"]["swapped"])
            if row["app"] in config["binary_sha256"]:
                self.assertEqual(row["binary_sha256_prefix"], config["binary_sha256"][row["app"]][:16])
            self.assertEqual(row["pace_ms"], 0)
            self.assertEqual([s["turn"] for s in row["samples"]], list(range(1, 101)))
            self.assertEqual(table.labels[row["app"]], f'{row["samples"][0]["tools"]} tools')
            for sample in row["samples"]:
                self.assertTrue(0 < sample["request_ms"] <= sample["send_ms"] <= sample["first_ms"] <= sample["idle_ms"])
        for app, cells in table.rows.items():
            rows = [r for r in records if r["app"] == app]
            turns = [sum(t["idle_ms"] for t in r["samples"]) for r in rows]
            total = median(t + r["startup_ms"] for t, r in zip(turns, rows))
            cpu = median(r["resources"]["cpu_ms"] for r in rows)
            memory = median(r["samples"][-1]["pss_mib"] for r in rows)
            sent = median(sum(t["request_bytes"] for t in r["samples"]) / 2**20 for r in rows)
            self.assertEqual(cells, [f"{total:.0f}", f"{median(turns):.0f}", f"{cpu:.0f}",
                                     f"{memory:.1f}", f"{sent:.2f}"])

    def test_published_measurements(self):
        table = Comparison("typing")
        table.feed((TUI.parent / "index.html").read_text())
        with (TUI / "trials.csv").open(newline="") as source:
            trials = list(csv.DictReader(source))
        self.assertEqual(len(trials), 2 * len(table.rows)**2)
        self.assertEqual(set(table.rows), {row["app"] for row in trials})
        for app, cells in table.rows.items():
            with self.subTest(app=app):
                runs = [row for row in trials if row["app"] == app]
                self.assertEqual(sorted(int(row["round"]) for row in runs), list(range(2 * len(table.rows))))
                keys = sorted(float(row[f"key_{i}_ms"]) for row in runs for i in range(16))
                p95 = keys[math.ceil(len(keys) * .95) - 1]
                startup = median(float(row["launch_ms"]) for row in runs)
                rss = median(float(row["rss_mib"]) for row in runs)
                self.assertEqual(cells, [f"{median(keys):.3f}", f"{p95:.3f}", f"{startup:.2f}", f"{rss:.2f}"])


    def test_native_sessions(self):
        for name, rounds, turns, pace in (("native-read", 8, 100, 0), ("native", 8, 100, 0),
                                          ("native-paced", 1, 3, 20)):
            reads = name == "native-read"
            table = Comparison("reads" if reads else "native")
            table.feed((TUI.parent / "index.html").read_text())
            with gzip.open(TUI / f"{name}.jsonl.gz", "rt") as source:
                records = [json.loads(line) for line in source]
            order = list(dict.fromkeys(row["app"] for row in records))
            self.assertEqual(set(table.rows), set(order))
            self.assertEqual(len(records), len(order) * rounds)
            for i, row in enumerate(records):
                n, pos = divmod(i, len(order))
                self.assertEqual(row["app"], order[(pos + n) % len(order)])
                self.assertEqual(row["round"], n)
                self.assertEqual(row["transport"], "native")
                self.assertEqual(row["pace_ms"], pace)
                self.assertFalse(row["resources"]["swapped"])
                self.assertEqual(len(row["samples"]), turns)
                for j, sample in enumerate(row["samples"], 1):
                    self.assertEqual(sample["turn"], j)
                    self.assertEqual(sample["reads"], int(reads))
                    self.assertTrue(0 < sample["request_ms"] <= sample["send_ms"]
                                    <= sample["first_ms"] <= sample["idle_ms"])
                    self.assertIn(f'{sample["tools"]} tools', table.labels[row["app"]])
                    if pace:
                        self.assertGreaterEqual(sample["server_span_us"], 11000 * pace)
                        self.assertLess(sample["first_ms"], sample["send_ms"] + 11 * pace)
            if pace:
                continue
            for app, cells in table.rows.items():
                chats = [r["samples"] for r in records if r["app"] == app]
                samples = [s for chat in chats for s in chat]
                idle = sorted(s["idle_ms"] for s in samples)
                first = median(s["first_ms"] for s in samples)
                memory = median(chat[-1]["pss_mib"] for chat in chats)
                self.assertEqual(cells, [f"{median(idle):.3f}", f"{idle[math.ceil(.95*len(idle))-1]:.3f}",
                                         f"{first:.3f}", f"{memory:.2f}"])

    def test_terminal_burst(self):
        table = Comparison("burst")
        table.feed((TUI.parent / "index.html").read_text())
        with (TUI / "direct-tui.csv").open(newline="") as source:
            records = list(csv.DictReader(source))
        self.assertEqual(set(table.rows), {row["app"] for row in records})
        for app, cells in table.rows.items():
            rows = [r for r in records if r["app"] == app]
            self.assertEqual([(int(r["round"]), int(r["turn"])) for r in rows],
                             [(n, turn) for n in range(len(table.rows)) for turn in (1, 2, 3)])
            for row in rows:
                self.assertEqual(row["delivery"], "0ms")
                self.assertTrue(0 < float(row["request_ms"]) < float(row["first_ms"]) <= float(row["tail_ms"]))
                self.assertIn(row["tools"] + " tools", table.labels[app])
            self.assertEqual(cells, [f"{median(float(r[key]) for r in rows):.2f}"
                                     for key in ("first_ms", "tail_ms", "request_ms", "rss_mib")])

    def test_shared_stream(self):
        table = Comparison("stream")
        table.feed((TUI.parent / "index.html").read_text())
        with (TUI / "stream.csv").open(newline="") as source:
            records = list(csv.DictReader(source))
        with (TUI / "trials.csv").open(newline="") as source:
            apps = {row["app"] for row in csv.DictReader(source)}
        self.assertEqual(set(table.rows), {row["app"] for row in records})
        self.assertEqual(len(records), len(apps)**2 * 3)
        for app, cells in table.rows.items():
            rows = [r for r in records if r["app"] == app]
            self.assertEqual([(int(r["round"]), int(r["turn"])) for r in rows],
                             [(n, turn) for n in range(len(apps)) for turn in (1, 2, 3)])
            for row in rows:
                self.assertTrue(0 < float(row["request_ms"]) < float(row["first_ms"]) < float(row["tail_ms"]))
                self.assertEqual(row["delivery"], "gated")
                self.assertGreater(int(row["request_bytes"]), 0)
                self.assertGreater(float(row["server_first_us"]), 0)
                self.assertGreater(float(row["server_tail_us"]), 0)
                self.assertEqual(int(row["title_calls"]), int(app == "codex" and row["turn"] == "1"))
                self.assertIn(row["tools"] + " tools", table.labels[app])
            self.assertEqual(cells, [f"{median(float(r[key]) for r in rows):.2f}"
                                     for key in ("first_ms", "tail_ms", "request_ms", "rss_mib")])

    def test_server_cost(self):
        page = (TUI.parent / "index.html").read_text()
        with (TUI / "stream.csv").open(newline="") as source:
            turns = list(csv.DictReader(source))
        times = sorted(float(row["server_first_us"]) for row in turns)
        self.assertIn(f"{median(times):.2f} µs", page)
        self.assertIn(f"{times[math.ceil(.95 * len(times)) - 1]:.2f} µs", page)
        shares = {app: median(float(r["server_first_us"]) / (10 * float(r["first_ms"]))
                              for r in turns if r["app"] == app) for app in {r["app"] for r in turns}}
        self.assertIn(f"{min(shares.values()):.2f}% to {max(shares.values()):.2f}%", page)
        with (TUI / "mock.csv").open(newline="") as source:
            trials = list(csv.DictReader(source))
        expected = {(n, padding, turn) for n in range(50) for padding in (0, 56000) for turn in (1, 2, 3)}
        sizes = {}
        for build in ("python", "size", "rust"):
            rows = [r for r in trials if r["implementation"] == build]
            keys = [(int(r["round"]), int(r["padding"]), int(r["turn"])) for r in rows]
            self.assertCountEqual(keys, expected)
            for key, row in zip(keys, rows):
                self.assertEqual(sizes.setdefault(key, row["request_bytes"]), row["request_bytes"])
                self.assertTrue(0 < float(row["first_us"]) < float(row["full_us"]))
            if build != "size":
                for padding in ("0", "56000"):
                    first = median(float(r["first_us"]) for r in rows if r["padding"] == padding)
                    self.assertIn(f"{first:.2f} µs", page)

    def test_paging(self):
        table = Comparison("paging")
        table.feed((TUI.parent / "index.html").read_text())
        with (TUI / "resume.csv").open(newline="") as source:
            records = list(csv.DictReader(source))
        with (TUI / "trials.csv").open(newline="") as source:
            apps = {row["app"] for row in csv.DictReader(source)}
        self.assertEqual(set(table.rows), apps)
        self.assertEqual(len(records), len(apps)**2 * 17)
        for app, cells in table.rows.items():
            pages, starts, shifts, memory = [], [], [], []
            for n in range(len(apps)):
                rows = [r for r in records if r["app"] == app and int(r["round"]) == n]
                self.assertEqual([r["action"] for r in rows], ["open"] + ["up"] * 8 + ["down"] * 8)
                self.assertEqual(int(rows[0]["last"]), 9999)
                self.assertEqual(int(rows[-1]["last"]), 9999)
                starts.append(float(rows[0]["ms"]))
                memory.append(float(rows[0]["rss_mib"]))
                for i, row in enumerate(rows):
                    self.assertEqual(int(row["step"]), i)
                    self.assertGreaterEqual(int(row["last"]) - int(row["first"]) + 1, 8)
                    if i and app == "fx":
                        self.assertEqual(row["ms"], "")
                        self.assertEqual(row["first"], rows[0]["first"])
                        self.assertEqual(row["last"], rows[0]["last"])
                        continue
                    if i:
                        delta = int(row["first"]) - int(rows[i-1]["first"])
                        self.assertGreater(delta if i > 8 else -delta, 0)
                        shifts.append(abs(delta))
                        pages.append(float(row["ms"]))
            if app == "fx":
                self.assertEqual(table.labels[app], "0 rows")
                self.assertEqual(cells, ["—", "—", f"{median(starts):.2f}", f"{median(memory):.2f}"])
                continue
            p95 = sorted(pages)[math.ceil(len(pages) * .95) - 1]
            self.assertEqual(cells, [f"{median(pages):.3f}", f"{p95:.3f}", f"{median(starts):.2f}",
                                     f"{median(memory):.2f}"])
            self.assertEqual(table.labels[app], f"{median(shifts):g} rows")


if __name__ == "__main__":
    unittest.main()
