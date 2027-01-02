#!/usr/bin/env python3
"""Check the Lumen study and homepage against the recorded rounds in headless Chrome."""
import csv
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
from statistics import median
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

SITE = Path(__file__).resolve().parents[1] / "site"
LUMEN = SITE / "lumen"
STUDY = LUMEN / "study"
BOLT = LUMEN / "pi-bolt"
LOG = LUMEN / "session-log"
TOOLS = LUMEN / "tools"
TASKS = ("stream", "cancel", "tool", "resume")
BUILD_NAMES = {"new": "Lumen (log)", "old": "Lumen (snapshot)"}
NAMES = {"claude": "Claude Code", "opencode": "OpenCode", "fx": "fx"}
LANGUAGES = {
    "Claude Code": "TypeScript",
    "Codex": "Rust",
    "Lumen": "Rust",
    "OpenCode": "TypeScript",
    "Pi": "TypeScript",
    "Pi-Bolt": "TypeScript",
    "fx": "Zig",
}
CHROME = os.environ.get("CHROME") or shutil.which("google-chrome") or shutil.which("chromium")

# Use a disposable copy so the published page needs no testing hooks.
PROBE = r"""
<script>
window.addEventListener("load", () => {
  const label = th => th.innerText.split(/\s*\n\s*/).join(" · ");
  const read = table => {
    const rows = [...table.tBodies[0].rows];
    return {
      values: rows.map(row => [
        label(row.cells[0]), [...row.querySelectorAll("td:not([hidden])")].map(td => td.innerText)
      ]),
      lowest: rows.filter(row => row.classList.contains("lowest")).map(row => label(row.cells[0])).sort()
    };
  };
  document.querySelectorAll("details").forEach(el => el.open = true);
  const results = {};
  const main = document.querySelector("#vm-study tbody");
  const initialMotion = main.getAnimations({subtree: true}).length;
  let moved = false;
  for (const section of document.querySelectorAll(".previous .comparison")) {
    for (const radio of section.querySelectorAll("input")) {
      radio.click();
      if (main.getAnimations({subtree: true}).length) moved = true;
      for (const table of section.querySelectorAll("table")) {
        const key = [section.id, table.dataset.storage].filter(Boolean).join("/") || "study";
        (results[key] ??= []).push(read(table));
      }
    }
  }
  const terminals = [];
  for (const chart of document.querySelectorAll(".terminal .comparison")) {
    for (const radio of chart.querySelectorAll("input")) {
      radio.click();
      terminals.push(read(chart.querySelector("table")).values);
    }
  }
  const overflow = document.documentElement.scrollWidth > innerWidth;
  const summary = document.querySelector("#vm-study .intro").innerText;
  const checks = document.querySelector("#vm-study .checks strong").innerText;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const icons = [...document.querySelectorAll(".previous tbody th")].map(th => {
    const img = th.querySelector("img");
    return [label(th).split(" · ")[0], img?.naturalWidth && img.alt];
  });
  parent.postMessage({width: innerWidth, overflow, terminals, results, summary, checks, initialMotion, moved, reduced, icons}, "*");
});
</script>
"""


STUDY_PROBE = """
<script>
window.addEventListener("load", () => {
  const series = JSON.parse(document.querySelector("#study").textContent).agents;
  const read = () => Object.fromEntries([...document.querySelectorAll("#ranking tr")]
    .map(r => [r.cells[0].textContent, r.cells[1].textContent]));
  const views = [];
  for (const b of document.querySelectorAll(".tabs button")) {
    b.click();
    views.push(read());
  }
  document.querySelectorAll(".tabs button")[1].click();
  const bolt = [...document.querySelectorAll("#ranking button")].find(b => b.textContent === "Pi-Bolt");
  bolt.click();
  document.querySelector("#plot").dispatchEvent(new KeyboardEvent("keydown",{key:"End"}));
  const last = bolt.closest("tr").lastElementChild.textContent;
  const zoomed = document.querySelectorAll("#graph path").length;
  document.querySelector("#reset").click();
  document.querySelector("#switch").click();
  const checkpoints = [...document.querySelectorAll("#memory tr")].map(row => [
    row.cells[0].textContent, row.querySelectorAll("circle").length,
    row.querySelector("small").textContent.trim()
  ]);
  const overflow = document.documentElement.scrollWidth > innerWidth;
  const icons = [...document.querySelectorAll("tbody th")].map(th => {
    const icon = th.querySelector("svg");
    return [th.textContent, icon?.getBBox().width && icon.getAttribute("aria-label")];
  });
  parent.postMessage({width: innerWidth, views, overflow, last, zoomed, icons,
    checkpoints, idle:series["pi-bolt"].series.idle_mib}, "*");
});
</script>
"""


class LumenChart(unittest.TestCase):
    def setUp(self):
        self.assertTrue(CHROME, "Set CHROME to a Chrome or Chromium executable")
        with (STUDY / "runs.csv").open(newline="") as f:
            self.rows = list(csv.DictReader(f))
        self.config = json.loads((STUDY / "summary.json").read_text())["config"]
        self.groups = {}
        for row in self.rows:
            self.assertEqual(row["eligible"], "True")
            agent = row["agent"]
            self.groups.setdefault(NAMES.get(agent, agent.title()), []).append(row)
        expected_runs = list(range(1, self.config["rounds"] + 1))
        for group in self.groups.values():
            self.assertEqual([int(row["run"]) for row in group], expected_runs)

    def test_shared_rounds(self):
        agents = set(self.config["agents"])
        self.assertTrue({"pi", "pi-bolt"} <= agents)
        hashes = self.config["binary_sha256"]
        self.assertNotEqual(hashes["pi"], hashes["pi-bolt"])
        rounds = {}
        for row in self.rows:
            self.assertEqual(row["storage"], "disk")
            self.assertEqual(row["turns"], "100")
            self.assertEqual(row["version"], hashes[row["agent"]][:16])
            self.assertEqual(row["helper"], self.config["helper_sha256"][:16])
            key = (row["boot"], row["run"])
            rounds.setdefault(key, []).append(row["agent"])
        for group in rounds.values():
            self.assertCountEqual(group, agents)

    def test_archives(self):
        with ZipFile(STUDY / "replay.zip") as archive:
            for line in archive.read("SHA256SUMS").decode().splitlines():
                digest, name = line.split()
                self.assertEqual(hashlib.sha256(archive.read(name)).hexdigest(), digest, name)
            for name in ("runs.csv", "summary.json", "index.html"):
                self.assertEqual(archive.read(name), (STUDY / name).read_bytes())
            self.assertEqual(archive.read("evals.md"), (LUMEN / "evals.md").read_bytes())
            checks = json.loads(archive.read("evals.json"))["rows"]
            self.assertCountEqual(
                [(r["agent"], r["task"]) for r in checks],
                [(agent, task) for agent in self.config["agents"] for task in TASKS],
            )
            for row in checks:
                self.assertEqual(row["status"], "pass")
                self.assertEqual(row["version"], self.config["binary_sha256"][row["agent"]][:16])
        # The older RAM-backed comparison still has a standalone replay tool.
        result = subprocess.check_output(
            [sys.executable, "replay.py", "--summary", "runs.csv"], cwd=LUMEN, text=True
        )
        self.assertIn("total_ms", result)

    def test_matched_tools(self):
        with tempfile.TemporaryDirectory() as tmp, ZipFile(TOOLS / "replay.zip") as archive:
            for line in archive.read("SHA256SUMS").decode().splitlines():
                digest, name = line.split()
                self.assertEqual(hashlib.sha256(archive.read(name)).hexdigest(), digest, name)
            for name in ("runs.csv", "catalog.json"):
                self.assertEqual(archive.read(name), (TOOLS / name).read_bytes())
            archive.extractall(tmp)
            subprocess.run(
                [sys.executable, "-B", "-O", "verify.py"], cwd=tmp, check=True, capture_output=True, timeout=10
            )
            boots = list(dict.fromkeys(row["boot"] for row in self.rows))
            logs = sorted(Path(tmp).glob("control-*.jsonl.gz"))
            self.assertEqual(len(boots), len(logs))
            for batch, boot in enumerate(boots, 1):
                with gzip.open(Path(tmp) / f"control-{batch}.jsonl.gz", "rt") as stream:
                    meta = json.loads(next(stream))
                self.assertEqual(meta["boot"], boot)
                self.assertNotEqual(meta["hashes"]["six"], self.config["helper_sha256"])
                for agent, digest in self.config["binary_sha256"].items():
                    self.assertEqual(meta["hashes"][agent], digest)

    def test_bolt_replay(self):
        result = subprocess.check_output(
            [sys.executable, "-B", "replay.py"], cwd=BOLT, text=True, timeout=10
        )
        for mode in ("disk", "tmpfs"):
            self.assertIn(f"{mode} pi-bolt ", result)

    def test_bolt_mismatched_csv(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in ("replay.py", "observations.zip"):
                shutil.copy(BOLT / name, tmp)
            with (BOLT / "runs.csv").open(newline="") as f:
                rows = list(csv.DictReader(f))
            rows[0]["write_bytes"] = str(int(rows[0]["write_bytes"]) + 1)
            with (Path(tmp) / "runs.csv").open("w", newline="") as f:
                writer = csv.DictWriter(f, fieldnames=rows[0].keys())
                writer.writeheader()
                writer.writerows(rows)
            result = subprocess.run(
                [sys.executable, "-B", "-O", "replay.py"], cwd=tmp, capture_output=True, text=True, timeout=10
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("CSV differs", result.stderr)

    def test_invalid_startup(self):
        with (LUMEN / "runs.csv").open(newline="") as f:
            rows = list(csv.DictReader(f))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "invalid.csv"
            for startup in ("nan", "-1"):
                with self.subTest(startup=startup):
                    rows[0]["startup_ms"] = startup
                    # A negative startup must fail even when the sum agrees.
                    rows[0]["total_ms"] = str(float(rows[0]["turns_ms"]) - 1)
                    with path.open("w", newline="") as out:
                        writer = csv.DictWriter(out, fieldnames=rows[0].keys())
                        writer.writeheader()
                        writer.writerows(rows)
                    result = subprocess.run(
                        [sys.executable, "replay.py", "--summary", path], cwd=LUMEN,
                        capture_output=True, text=True, timeout=10,
                    )
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("invalid measurement for startup_ms", result.stderr)

    def test_session_log(self):
        with tempfile.TemporaryDirectory() as tmp, ZipFile(LOG / "replay.zip") as archive:
            for line in archive.read("SHA256SUMS").decode().splitlines():
                digest, name = line.split()
                self.assertEqual(hashlib.sha256(archive.read(name)).hexdigest(), digest, name)
            archive.extractall(tmp)
            output = subprocess.check_output(
                [sys.executable, "-B", "-O", "verify.py"], cwd=tmp, text=True, timeout=10
            )
            self.assertIn("total_ms reduction % 12.1 paired wins 24 / 24", output)
            expected = []
            for boot in ("1", "2"):
                with (Path(tmp) / f"boot{boot}" / "lumen-session-log.csv").open(newline="") as f:
                    expected.extend(dict(boot=boot, **row) for row in csv.DictReader(f))
        with (LOG / "runs.csv").open(newline="") as f:
            self.assertEqual(list(csv.DictReader(f)), expected)
        for boot in ("1", "2"):
            pairs = {}
            for row in expected:
                if row["boot"] == boot and row["storage"] == "disk":
                    pairs.setdefault(row["run"], {})[row["agent"]] = row
            for pair in pairs.values():
                self.assertLess(float(pair["new"]["total_ms"]), float(pair["old"]["total_ms"]))
                self.assertEqual(pair["new"]["prompt_bytes"], pair["old"]["prompt_bytes"])
                reduction = 1 - int(pair["new"]["write_bytes"]) / int(pair["old"]["write_bytes"])
                self.assertEqual(round(100 * reduction), 63)

    @staticmethod
    def chart(groups, *, traffic=False):
        metrics = [("total_ms", "ms", 0), ("elapsed_ms", "ms", 0), ("cpu_ms", "ms", 0), ("idle_mib", "MiB", 1)]
        metrics.append(("prompt_bytes" if traffic else "write_bytes", "MiB", 2))
        result = []
        order = list(groups)
        for key, unit, digits in metrics:
            medians = {}
            for name, group in groups.items():
                value = median(float(row[key]) for row in group)
                if key.endswith("_bytes"):
                    value /= 1024**2
                # Highlight ties at the precision readers see.
                medians[name] = round(value, digits)
            order.sort(key=medians.__getitem__)
            values = [[name, [f"{medians[name]:,.{digits}f} {unit}"]] for name in order]
            minimum = min(medians.values())
            lowest = sorted(name for name, value in medians.items() if value == minimum)
            result.append({"values": values, "lowest": lowest if len(lowest) < len(groups) else []})
        return result

    def test_homepage(self):
        def label(name, count):
            setting = f"{count} tools" if count else "Tools off"
            return f"{name} · {setting}"

        catalog = json.loads((TOOLS / "catalog.json").read_text())
        self.assertEqual(set(catalog), set(self.config["agents"]))
        agents = {}
        for agent, tools in catalog.items():
            name = NAMES.get(agent, agent.title())
            agents[label(name, len(tools["names"]))] = self.groups[name]
        profiles = {}
        with (TOOLS / "runs.csv").open(newline="") as f:
            for row in csv.DictReader(f):
                name = "Lumen" if row["case"].startswith("lumen") else "Pi-Bolt"
                profiles.setdefault(label(name, int(row["tools"])), []).append(row)
        charts = {
            "study": self.chart(agents, traffic=True),
            "tool-comparison": self.chart(profiles, traffic=True),
        }
        with (LOG / "runs.csv").open(newline="") as f:
            trials = [row for row in csv.DictReader(f) if row["boot"] == "2"]
        for mode in ("tmpfs", "disk"):
            by_agent = {}
            for row in trials:
                if row["storage"] != mode:
                    continue
                agent = row["agent"]
                by_agent.setdefault(BUILD_NAMES.get(agent, agent.title()), []).append(row)
            charts["log-comparison/" + mode] = self.chart(by_agent)
        pairs = {}
        for row in self.rows:
            pairs.setdefault((row["boot"], row["run"]), {})[row["agent"]] = float(row["total_ms"])
        wins = sum(pair["lumen"] < pair["pi-bolt"] for pair in pairs.values())
        html = (LUMEN / "index.html").read_text()
        html = html.replace('href="/', f'href="{SITE.as_uri()}/').replace('src="/', f'src="{SITE.as_uri()}/')
        html = html.replace("<head>", f'<head><base href="{LUMEN.as_uri()}/">')
        for values in self.probe(html, PROBE):
            self.assertTrue(values["terminals"])
            for view in values["terminals"]:
                numbers = []
                for name, cells in view:
                    self.assertEqual(len(cells), 1)
                    if cells[0] == "—":
                        self.assertEqual(name.split(" · ")[0], "fx")
                        continue
                    self.assertRegex(cells[0], r"^[0-9,.]+ (ms|MiB)$")
                    numbers.append(float(cells[0].split()[0].replace(",", "")))
                self.assertEqual(numbers, sorted(numbers))
            self.assertEqual(values["results"], charts)
            self.assertEqual(values["initialMotion"], 0)
            self.assertEqual(values["moved"], not values["reduced"])
            self.assertIn(f"All {len(self.rows)} chats completed", values["summary"])
            self.assertIn(f"{wins} of {len(pairs)} paired rounds", values["summary"])
            total = len(self.groups) * len(TASKS)
            self.assertEqual(values["checks"], f"{total} of {total} checks passed.")

    def test_study(self):
        keys = ("total_ms", "idle_mib", "peak_mib", "cpu_ms", "write_bytes", "prompt_bytes")
        for values in self.probe((STUDY / "index.html").read_text(), STUDY_PROBE):
            idle = [float(row["idle_mib"]) for row in self.groups["Pi-Bolt"]]
            self.assertEqual(values["idle"], idle)
            self.assertEqual(values["last"], f"{idle[-1]:.2f}")
            self.assertEqual(values["zoomed"], 1)
            self.assertEqual({r[0] for r in values["checkpoints"]}, set(self.groups))
            for agent, dots, count in values["checkpoints"]:
                self.assertEqual(dots, 4)
                self.assertEqual(count, "n=" + str(sum(bool(r["growth_mib"]) for r in self.groups[agent])))
            for key, view in zip(keys, values["views"], strict=True):
                self.assertEqual(set(view), set(self.groups))
                displayed = [float(value.replace(",", "")) for value in view.values()]
                self.assertEqual(displayed, sorted(displayed))
                for name, group in self.groups.items():
                    value = median(float(row[key]) for row in group)
                    if key.endswith("_bytes"):
                        value /= 1024 ** 2
                    tolerance = .50001 if key.endswith("_ms") else .00501
                    self.assertAlmostEqual(float(view[name].replace(",", "")), value, delta=tolerance)

    def probe(self, html, probe):
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "index.html"
            (Path(tmp) / "probe.html").write_text(html.replace("</body>", probe + "</body>"))
            # Chrome can clamp the outer window to 500px. A child frame
            # has its own layout viewport even when the window is wider.
            for width in (320, 390, 1280):
                with self.subTest(width=width):
                    page.write_text(f"""<!doctype html><body><script>
                        addEventListener("message", event => {{
                          if (event.source !== frames[0]) return;
                          document.body.textContent = "LUMEN_PROBE=" + JSON.stringify(event.data);
                        }});
                    </script><iframe src="probe.html" width="{width}" height="900"></iframe>""")
                    result = subprocess.run(
                        [CHROME, "--headless", "--disable-gpu", "--no-first-run",
                         f"--user-data-dir={tmp}/profile", f"--window-size={width},900",
                         "--dump-dom", page.as_uri()],
                        capture_output=True, text=True, check=True, timeout=30,
                    )
                    _, marker, data = result.stdout.partition("LUMEN_PROBE=")
                    self.assertTrue(marker, result.stderr[-500:])
                    values, _ = json.JSONDecoder().raw_decode(data)
                    self.assertEqual(values["width"], width)
                    self.assertFalse(values["overflow"])
                    for name, language in values["icons"]:
                        self.assertEqual(language, LANGUAGES[name.split(" (")[0]], name)
                    yield values


if __name__ == "__main__":
    unittest.main()
