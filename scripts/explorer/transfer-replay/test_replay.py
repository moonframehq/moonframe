"""Closed fixture regression tests. Every behavioral check runs the real Luau VM."""

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from observations import HOSTS, extract
from replay import LIMIT, PIN, RAW, RECORD, ROOT, canonical, digest, resources, verify


class ReplayTests(unittest.TestCase):
    def setUp(self):
        self.data = RECORD.read_bytes()
        self.document = json.loads(self.data)
        self.first = self.document["cases"][0]

    def refuse(self, reason):
        # Even when a damaged record has been rechecksummed, require a
        # matching evaluation against the independently approved fixture.
        data = canonical(self.document).encode()
        with self.assertRaisesRegex(ValueError, reason):
            verify(data, digest(data))

    def test_unmodified_after_exit(self):
        verify(self.data, PIN.read_text().strip())

    def test_portable_without_renderer_logs_or_sidecar(self):
        with tempfile.TemporaryDirectory() as folder:
            isolated = Path(folder) / "scripts/explorer"
            harness = isolated / "transfer-replay"
            destination = isolated / "raw/transfer-replay"
            harness.mkdir(parents=True)
            destination.mkdir(parents=True)
            for filename in ("observations.py", "replay.py"):
                shutil.copy(Path(__file__).with_name(filename), harness)
            shutil.copy(RECORD, destination)
            subprocess.run(
                [sys.executable, "-B", harness / "replay.py", "verify",
                 "--repo", ROOT, "--pin", PIN.read_text().strip()],
                cwd=folder, check=True, timeout=65, capture_output=True,
            )

    def test_edited_origin_revision(self):
        picked = self.first["observed"][0]["pick"]["revision"].encode()
        with self.assertRaisesRegex(ValueError, "receipt digest"):
            verify(self.data.replace(picked, b"0" * 16), PIN.read_text().strip())

    def test_size_bound(self):
        with self.assertRaisesRegex(ValueError, "budget"):
            verify(b" " * (LIMIT + 1), "")

    def test_missing_control(self):
        self.document["cases"].pop()
        self.refuse("missing control")

    def test_missing_fixture(self):
        with tempfile.TemporaryDirectory() as empty:
            with self.assertRaisesRegex(ValueError, "missing fixture"):
                resources(Path(empty))

    def test_missing_sidebar(self):
        del self.document["sources"]["sidebar"]
        self.refuse("missing or changed sidebar")

    def test_source_drift(self):
        self.document["sources"]["conversation-list"] = "0" * 64
        self.refuse("missing or changed conversation-list")

    def test_missing_width(self):
        del self.first["observed"][0]["pick"]["width"]
        self.refuse("missing or incorrect measurement")

    def test_missing_path(self):
        del self.first["observed"][0]["pick"]["path"]
        self.refuse("missing path")

    def test_other_private_row(self):
        self.first["observed"][0]["pick"]["path"][-1] = 0
        self.refuse("isolated replay refused")

    def test_stale_preview(self):
        self.first["core"]["preview"]["base"] = self.first["core"]["unmeasured"]["revision"]
        self.refuse("review revision")

    def test_stale_host_load(self):
        self.first["observed"][0]["loaded"]["base"] = "0" * 16
        self.refuse("host revision")

    def test_changed_point(self):
        self.first["observed"][0]["pick"]["point"] = [0, 0]
        self.refuse("host observation")

    def test_changed_geometry(self):
        self.first["observed"][0]["preview"]["time"][1] += 1
        self.refuse("geometry changed")

    def test_forged_decision(self):
        for stage in ("preview", "loaded"):
            self.first["core"][stage]["decision"]["shown"] = True
        self.refuse("decision or effect mismatch")

    def test_forged_effect(self):
        self.first["core"]["search_probe"]["delivered"] = 1
        self.refuse("decision or effect mismatch")

    def test_actual_host_order_and_geometry(self):
        for host in HOSTS:
            log = RAW / "transfer-workflow" / (host.lower() + ".log")
            rows = extract(log, host)
            for case in self.document["cases"]:
                for origin in case["observed"]:
                    if origin["host"] == host:
                        key = origin["pick"]["width"], str(origin["inspection"]).lower()
                        self.assertEqual(rows[key], origin)
            lines = log.read_text().splitlines()
            a = next(i for i, line in enumerate(lines) if line.startswith("visible_hit,"))
            b = next(i for i, line in enumerate(lines) if line.startswith("replay_hit,"))
            lines[a], lines[b] = lines[b], lines[a]
            with tempfile.TemporaryDirectory() as folder:
                reordered = Path(folder) / "reordered.log"
                reordered.write_text("\n".join(lines))
                with self.assertRaisesRegex(ValueError, "event order"):
                    extract(reordered, host)

    def test_no_fixture_values_or_private_payload(self):
        def strings(value):
            if isinstance(value, dict):
                yield from value.keys()
                for item in value.values():
                    yield from strings(item)
            elif isinstance(value, list):
                for item in value:
                    yield from strings(item)
            elif isinstance(value, str):
                yield value

        fields = set(strings(self.document))
        self.assertTrue(fields.isdisjoint({
            "fake", "b", "Example", "Bea", "9:41", "9:42", "Hi", "Bye", "#0000ff", "#ff0000",
            "synthetic-search", "set_search", "select_chat", "relay", "selected", "filter", "all",
            "conversations", "id", "msg", "search", "query", "action", "state", "props",
        }))
        for token in (str(ROOT), ".luau", "9:4", "Example", "Bea", "Bye", "fake"):
            self.assertNotIn(token.encode(), self.data)


if __name__ == "__main__":
    unittest.main(verbosity=2)
