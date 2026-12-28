"""Drive the machines provider through stdin/stdout, against a fake sheprd."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest

PROVIDER = Path(__file__).resolve().parents[1] / "examples/plugins/machines/providers/machines/machines.sh"

LISTING = "VM slots: 1 of 29 in use, 28 available\n" \
    "default\trunning\t4 CPUs\t4 GB\t2560x1600\t13.9 GB on disk\tunreserved\n" \
    "mac\tstopped\t8 CPUs\t16 GB\tfit\t40 GB on disk\treserved by pane 3\n"


class MachinesProviderTest(unittest.TestCase):
    def run_provider(self, lines, script):
        with tempfile.TemporaryDirectory() as folder:
            fake = Path(folder) / "sheprd"
            log = Path(folder) / "log"
            fake.write_text("#!/usr/bin/env bash\n" + textwrap.dedent(script).replace("LOG", str(log)))
            fake.chmod(0o755)
            # Compact, `from` first, as the app sends them.
            stdin = "".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines)
            result = subprocess.run(
                ["bash", str(PROVIDER)], input=stdin, capture_output=True, text=True, timeout=20,
                env={**os.environ, "SHEPRD_BIN": str(fake)},
            )
            ran = log.read_text().splitlines() if log.exists() else []
            return [json.loads(line) for line in result.stdout.splitlines()], ran

    def test_lists_machines(self):
        published, _ = self.run_provider([], f"""
            [ "$1 $2" = "machine list" ] && printf '{LISTING}'
        """.replace("{LISTING}", LISTING.replace("\t", "\\t").replace("\n", "\\n")))
        self.assertEqual(len(published), 1)
        first = published[0]
        self.assertTrue(first["available"])
        self.assertEqual(first["slots"], "1 of 29 in use, 28 available")
        self.assertEqual([m["name"] for m in first["machines"]], ["default", "mac"])
        self.assertEqual(first["machines"][0], {
            "name": "default", "state": "running", "cpus": 4, "memory": 4, "display": "2560x1600",
            "disk": 13.9, "reservation": "unreserved", "reserved": False,
        })
        self.assertTrue(first["machines"][1]["reserved"])

    def test_actions_run_one_named_machine(self):
        published, ran = self.run_provider([
            {"from": "vms", "message": {"start": "default"}},
            {"from": "vms", "message": {"delete": "default"}},
            {"from": "vms", "message": {"start": "a; rm -rf /"}},
            {"from": "vms", "message": {"suspend": "--host=evil"}},
            {"from": "vms", "message": {"release": "-x"}},
        ], """
            echo "$*" >> LOG
            [ "$2" = list ] && exit 4
            [ "$2" = start ] && { echo "no room" >&2; exit 1; }
            exit 0
        """)
        self.assertEqual([line for line in ran if line != "machine list"], ["machine start default"])
        self.assertIn("start default", [p.get("busy") for p in published])
        self.assertEqual(published[-1].get("error"), "no room")
        self.assertEqual(published[-1]["machines"], [])

    def test_a_busy_sheprd_keeps_the_last_list(self):
        listing = LISTING.replace("\t", "\\t").replace("\n", "\\n")
        for code in (6, 7):
            published, ran = self.run_provider([{"from": "vms", "message": "refresh"}] * 2, f'''
                echo "$*" >> LOG
                [ "$(wc -l < LOG)" -eq 2 ] && {{ echo "handling other requests" >&2; exit {code}; }}
                printf '{listing}'
            ''')
            self.assertEqual(len(ran), 3)
            # Nothing new was said: the list from before still stands.
            self.assertEqual([p["available"] for p in published], [True])

    def test_a_kept_list_says_how_an_action_goes(self):
        listing = LISTING.replace("\t", "\\t").replace("\n", "\\n")
        published, _ = self.run_provider([{"from": "vms", "message": {"start": "mac"}}], f'''
            [ "$2" = start ] && {{ echo "no room" >&2; exit 1; }}
            echo "$*" >> LOG
            [ "$(wc -l < LOG)" -gt 1 ] && {{ echo "handling other requests" >&2; exit 6; }}
            printf '{listing}'
        ''')
        self.assertEqual([(p.get("busy"), p.get("error")) for p in published],
                         [(None, None), ("start mac", None), (None, "no room")])
        for p in published:
            self.assertEqual([m["name"] for m in p["machines"]], ["default", "mac"])

    def test_a_sheprd_busy_from_the_start_says_so(self):
        published, _ = self.run_provider([], '''
            echo "handling other requests" >&2; exit 6
        ''')
        self.assertEqual(published, [
            {"available": False, "reason": "handling other requests", "machines": []},
        ])

    def test_without_sheprd(self):
        result = subprocess.run(
            ["bash", str(PROVIDER)], input="", capture_output=True, text=True, timeout=20,
            env={**os.environ, "SHEPRD_BIN": "/nonexistent/sheprd"},
        )
        self.assertEqual(json.loads(result.stdout.splitlines()[0]),
                         {"available": False, "reason": "Sheprd is not installed here", "machines": []})


if __name__ == "__main__":
    unittest.main()
