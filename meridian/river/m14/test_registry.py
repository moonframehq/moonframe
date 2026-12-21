"""Catalog contract, including changes made by future image builders."""

import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parent), *sys.path]):
    import registry


def panel(**changes):
    return dict({"id": "timer-2", "title": "Timer", "detail": "Count down",
                 "key": "R", "icon": "tally", "kind": "panel"}, **changes)


class Catalog(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.path = Path(root.name) / "apps.json"

    def read(self, apps):
        self.path.write_text(json.dumps(apps), encoding="utf-8")
        return registry.load(self.path)

    def test_launcher_contract(self):
        expected = [
            ("notes", "Field Notes", "Write and edit notes", "N", "notes", "native"),
            ("files", "Files", "Browse Documents", "F", "files", "native"),
            ("tasks", "Tasks", "Track your to-dos", "T", "tasks", "saved"),
            ("convert", "Convert", "Convert units", "C", "convert", "panel"),
            ("tally", "Tally", "Keep count", "A", "tally", "saved"),
            ("split", "Split", "Share a bill", "S", "split", "panel"),
        ]
        fields = ("id", "title", "detail", "key", "icon", "kind")
        self.assertEqual(registry.APPS[:len(expected)], [dict(zip(fields, row)) for row in expected])

    def test_order_reusable_icons_and_limits(self):
        apps = [panel(id=f"t{i}", key=key) for i, key in enumerate("LKJIHGFEDCBA")]
        apps[0].update(id="a" * 24, title="É" * 32, detail="b" * 64)
        self.assertEqual(self.read(apps), apps)
        with self.assertRaises(ValueError):
            self.read(apps + [panel()])

    def test_wire_format(self):
        raw = json.dumps([panel()]).encode()
        for data in (b"", b"\xff", b"[" * 1500 + b"]" * 1500, raw + b"null",
                     raw + b" " * 16384, raw.replace(b'{', b'{"\\u0069d":"timer-2",')):
            with self.subTest(prefix=data[:40]), self.assertRaises(ValueError):
                self.path.write_bytes(data)
                registry.load(self.path)

    def test_exact_schema(self):
        for bad in ([], None, panel(), [1], [panel(command="sh")], [panel(path="/tmp")],
                    [panel(args=[])], [panel(storage="tasks")]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                self.read(bad)
        for field in panel():
            missing = panel()
            del missing[field]
            for bad in (missing, panel(**{field: []}), panel(**{field: True})):
                with self.subTest(bad=bad), self.assertRaises(ValueError):
                    self.read([bad])

    def test_identifiers_keys_and_icons(self):
        for second in (panel(key="Z"), panel(id="other")):
            with self.assertRaises(ValueError):
                self.read([panel(), second])
        for field, values in {
            "id": ("", "2a", "-a", "Notes", "a_b", "../a", "é", "a\n", "a" * 25,
                   "shutdown", "shell", "river", "wm", "control", "signals"),
            "key": ("", "Q", "q", "a", "1", "AA", "A\n", "É"),
            "icon": ("", "other", "../notes"),
        }.items():
            for value in values:
                with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                    self.read([panel(**{field: value})])

    def test_kind_cannot_grant_access(self):
        for app in [*registry.APPS, panel()]:
            for kind in {"native", "saved", "panel", "exec"} - {app["kind"]}:
                with self.subTest(name=app["id"], kind=kind), self.assertRaises(ValueError):
                    self.read([dict(app, kind=kind)])

    def test_readable_labels(self):
        for field, limit in (("title", 32), ("detail", 64)):
            for value in ("", " ", " A", "A ", "A\nB", "A\tB", "A\x00", "A\x7f",
                          "A\u202eB", "A\ud800", "\u0300", "a" * (limit + 1)):
                with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                    self.read([panel(**{field: value})])


if __name__ == "__main__":
    unittest.main()
