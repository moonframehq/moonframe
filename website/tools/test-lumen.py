#!/usr/bin/env python3
"""Check the Lumen study and homepage against the recorded rounds in headless Chrome."""
import csv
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
NAMES = {"claude": "Claude Code", "opencode": "OpenCode", "fx": "fx"}
CHROME = os.environ.get("CHROME") or shutil.which("google-chrome") or shutil.which("chromium")

# Use a disposable copy so the published page needs no testing hooks.
PROBE = """
<script>
window.addEventListener("load", () => {
  const read = table => Object.fromEntries([...table.tBodies[0].rows].map(row => [
    row.cells[0].innerText, [...row.querySelectorAll("td:not([hidden])")].map(td => td.innerText)
  ]));
  const results = {};
  for (const section of document.querySelectorAll(".comparison")) {
    for (const radio of section.querySelectorAll("input")) {
      radio.click();
      for (const table of section.querySelectorAll("table")) {
        (results[table.dataset.storage || "study"] ??= []).push(read(table));
      }
    }
  }
  document.querySelectorAll("details").forEach(el => el.open = true);
  const overflow = document.documentElement.scrollWidth > innerWidth;
  parent.postMessage({width: innerWidth, overflow, results}, "*");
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
  document.querySelector("#ranking button").click();
  document.querySelector("#plot").dispatchEvent(new KeyboardEvent("keydown",{key:"End"}));
  const last = document.querySelector("#ranking td:last-child").textContent;
  const zoomed = document.querySelectorAll("#graph path").length;
  document.querySelector("#reset").click();
  document.querySelector("#switch").click();
  const checkpoints = [...document.querySelectorAll("#memory tr")].map(row => [
    row.cells[0].textContent, row.querySelectorAll("circle").length,
    row.querySelector("small").textContent.trim()
  ]);
  const overflow = document.documentElement.scrollWidth > innerWidth;
  parent.postMessage({width: innerWidth, views, overflow, last, zoomed,
    checkpoints, idle:series.lumen.series.idle_mib}, "*");
});
</script>
"""


class LumenChart(unittest.TestCase):
    def setUp(self):
        self.assertTrue(CHROME, "Set CHROME to a Chrome or Chromium executable")
        with (STUDY / "runs.csv").open(newline="") as f:
            self.rows = list(csv.DictReader(f))
        self.groups = {}
        for row in self.rows:
            self.assertEqual(row["eligible"], "True")
            agent = row["agent"]
            self.groups.setdefault(NAMES.get(agent, agent.title()), []).append(row)
        for group in self.groups.values():
            self.assertEqual([int(row["run"]) for row in group], list(range(1, 101)))

    def test_archives(self):
        with ZipFile(STUDY / "replay.zip") as archive:
            for name in ("runs.csv", "summary.json", "index.html"):
                self.assertEqual(archive.read(name), (STUDY / name).read_bytes())
        # The older RAM-backed comparison still has a standalone replay tool.
        result = subprocess.check_output(
            [sys.executable, "replay.py", "--summary", "runs.csv"], cwd=LUMEN, text=True
        )
        self.assertIn("total_ms", result)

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

    def test_homepage(self):
        expected = []
        for key, unit in (("total_ms", "ms"), ("elapsed_ms", "ms"), ("cpu_ms", "ms"), ("idle_mib", "MiB")):
            values = {}
            for name, group in self.groups.items():
                value = median(float(row[key]) for row in group)
                values[name] = [f"{value:,.0f} ms" if unit == "ms" else f"{value:,.1f} MiB"]
            expected.append(values)
        charts = {"study": expected}
        with (BOLT / "runs.csv").open(newline="") as f:
            trials = list(csv.DictReader(f))
        for mode in ("tmpfs", "disk"):
            by_agent = {}
            for row in trials:
                if row["storage"] == mode:
                    by_agent.setdefault(row["agent"].title(), []).append(row)
            charts[mode] = []
            for key in ("total_ms", "elapsed_ms", "cpu_ms", "idle_mib", "write_bytes"):
                values = {}
                for name, group in by_agent.items():
                    value = median(float(row[key]) for row in group)
                    if key == "write_bytes":
                        values[name] = [f"{value / 1024**2:.2f} MiB"]
                    elif key == "idle_mib":
                        values[name] = [f"{value:.1f} MiB"]
                    else:
                        values[name] = [f"{value:,.0f} ms"]
                charts[mode].append(values)
        html = (LUMEN / "index.html").read_text()
        html = html.replace('href="/', f'href="{SITE.as_uri()}/').replace('src="/', f'src="{SITE.as_uri()}/')
        html = html.replace("<head>", f'<head><base href="{LUMEN.as_uri()}/">')
        for values in self.probe(html, PROBE):
            self.assertEqual(values["results"], charts)

    def test_study(self):
        keys = ("total_ms", "idle_mib", "peak_mib", "cpu_ms", "write_bytes", "prompt_bytes")
        for values in self.probe((STUDY / "index.html").read_text(), STUDY_PROBE):
            idle = [float(row["idle_mib"]) for row in self.groups["Lumen"]]
            self.assertEqual(values["idle"], idle)
            self.assertEqual(values["last"], f"{idle[-1]:.2f}")
            self.assertEqual(values["zoomed"], 1)
            self.assertEqual({r[0] for r in values["checkpoints"]}, set(self.groups))
            for agent, dots, count in values["checkpoints"]:
                self.assertEqual(dots, 4)
                self.assertEqual(count, "n=" + str(sum(bool(r["growth_mib"]) for r in self.groups[agent])))
            for key, view in zip(keys, values["views"], strict=True):
                self.assertEqual(set(view), set(self.groups))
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
                    yield values


if __name__ == "__main__":
    unittest.main()
