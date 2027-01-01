#!/usr/bin/env python3
"""Compare the Lumen chart with the replay tool's medians in headless Chrome."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

SITE = Path(__file__).resolve().parents[1] / "site"
LUMEN = SITE / "lumen"
CHROME = os.environ.get("CHROME") or shutil.which("google-chrome") or shutil.which("chromium")

# Use a disposable copy so the published page needs no testing hooks.
PROBE = """
<script>
window.addEventListener("load", () => {
  const rows = [...document.querySelectorAll(".comparison tbody tr")];
  const read = () => Object.fromEntries(rows.map(row => [
    row.cells[0].innerText, [...row.querySelectorAll("td:not([hidden])")].map(td => td.innerText)
  ]));
  const results = [];
  for (const radio of document.querySelectorAll(".comparison input")) {
    radio.click();
    results.push(read());
  }
  document.querySelector("#replay").open = true;
  const overflow = document.documentElement.scrollWidth > innerWidth;
  document.body.textContent = "LUMEN_PROBE=" + JSON.stringify({overflow, results});
});
</script>
"""


class LumenChart(unittest.TestCase):
    def test_replay(self):
        self.assertTrue(CHROME, "Set CHROME to a Chrome or Chromium executable")
        summary = subprocess.check_output(
            [sys.executable, "replay.py", "--summary", "runs.csv"], cwd=LUMEN, text=True
        )
        names = {"claude": "Claude Code", "opencode": "OpenCode", "fx": "fx"}
        expected = [{}, {}, {}, {}]
        for line in summary.splitlines()[1:]:
            agent, total, turns, cpu, ram = line.split()
            values = [
                *(f"{int(ms):,} ms" for ms in (total, turns, cpu)),
                f"{float(ram):.1f} MiB",
            ]
            for metric, value in zip(expected, values, strict=True):
                metric[names.get(agent, agent.title())] = [value]

        html = (LUMEN / "index.html").read_text()
        html = html.replace('href="/', f'href="{SITE.as_uri()}/').replace('src="/', f'src="{SITE.as_uri()}/')
        html = html.replace("<head>", f'<head><base href="{LUMEN.as_uri()}/">')
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "index.html"
            page.write_text(html.replace("</body>", PROBE + "</body>"))
            for width in (390, 1280):
                with self.subTest(width=width):
                    result = subprocess.run(
                        [CHROME, "--headless", "--disable-gpu", "--no-first-run",
                         f"--user-data-dir={tmp}/profile", f"--window-size={width},900",
                         "--dump-dom", page.as_uri()],
                        capture_output=True, text=True, check=True, timeout=30,
                    )
                    _, marker, data = result.stdout.partition("LUMEN_PROBE=")
                    self.assertTrue(marker, result.stderr[-500:])
                    values, _ = json.JSONDecoder().raw_decode(data)
                    self.assertFalse(values["overflow"])
                    self.assertEqual(values["results"], expected)


if __name__ == "__main__":
    unittest.main()
