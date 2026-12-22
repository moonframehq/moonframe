"""Run against the installed worker and the bundled Luau apps, without GTK."""

import json
from pathlib import Path
import subprocess
import sys
import unittest

WORKER = "/usr/bin/meridian-ui"


def flatten(scene):
    for node in scene["children"]:
        yield node
        if "children" in node:
            yield from flatten(node)


def require_disposable_home():
    if not Path("/run/meridian-build-check").is_file():
        raise RuntimeError("Run only inside the disposable desktop image build")


class Apps(unittest.TestCase):
    def setUp(self):
        require_disposable_home()

    def start(self, name, title=None):
        child = subprocess.Popen([WORKER, name], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.addCleanup(self.shutdown, child)
        self.child = child
        self.read(0)
        self.assertEqual(self.scene["title"], title or name.capitalize())

    def shutdown(self, child):
        child.stdin.close()
        try:
            self.assertEqual(child.wait(timeout=5), 0)
            self.assertEqual(child.stdout.read(1), b"")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            child.stdout.close()

    def read(self, revision, rejected=False):
        line = self.child.stdout.readline(65537)
        self.assertLessEqual(len(line), 65536)
        self.assertTrue(line.endswith(b"\n"))
        self.scene = json.loads(line)
        self.assertEqual(self.scene["revision"], revision)
        self.assertEqual(bool(self.scene["error"]), rejected)
        self.nodes = list(flatten(self.scene))

    def result(self, expected):
        self.assertEqual([n["text"] for n in self.nodes if n["style"] == "result"], [expected])

    def send(self, label=None, *, value=None, submit=False, rejected=False):
        revision = self.scene["revision"]
        if label is None:
            [node] = [n for n in self.nodes if n["kind"] == "input"]
            fields = dict(event="submit") if submit else dict(event="change", value=value)
        else:
            [node] = [n for n in self.nodes if n.get("label") == label]
            fields = dict(event="click")
        request = dict(revision=revision, target=node["target"], **fields)
        self.child.stdin.write(json.dumps(request).encode() + b"\n")
        self.child.stdin.flush()
        self.read(revision if rejected else revision + 1, rejected)

    def test_convert(self):
        self.start("convert")
        self.result("— mi")
        self.send("Clear", rejected=True)
        self.send(value="12")
        self.result("7.46 mi")
        self.send("Reverse")
        self.result("19.31 km")
        self.send("Temp")
        self.result("53.60 °F")
        self.send(value="-40")
        self.result("-40.00 °F")
        self.send("Weight")
        self.send(value="1")
        self.result("2.20 lb")
        for raw in ("1e999", "100000", "NaN", ".", "3.3.3"):
            self.send(value=raw)
            self.result("— lb")
        self.send("Clear")
        self.assertEqual([n["value"] for n in self.nodes if n["kind"] == "input"], [""])

    def test_tally(self):
        self.start("tally")
        self.result("0")
        for label in ("Subtract", "Undo", "Reset"):
            self.send(label, rejected=True)
        for label, expected in (("Add", 1), ("5", 1), ("Add", 6), ("Subtract", 1),
                                ("Undo", 6), ("Reset", 0), ("Undo", 6), ("10", 6), ("Add", 16)):
            self.send(label)
            self.result(str(expected))
            self.assertEqual(self.scene.get("state"), "saved")
        self.doCleanups()
        self.start("tally")
        self.assertEqual(self.scene.get("state"), "restored")
        self.result("16")
        self.send("Undo", rejected=True)
        self.send("Add")
        self.result("26")

    def test_tasks(self):
        self.start("tasks")
        self.send("Add", rejected=True)
        self.send(value="x" * 121)
        self.send("Add", rejected=True)
        self.send(value="Low tide")
        self.assertNotIn("state", self.scene)
        self.send(submit=True)
        self.assertEqual(self.scene.get("state"), "saved")
        self.send("Low tide")
        self.assertEqual(self.scene.get("state"), "saved")
        self.send(value="Unfinished draft")
        self.doCleanups()
        self.start("tasks")
        self.assertEqual(self.scene.get("state"), "restored")
        [row] = [n for n in self.nodes if n["kind"] == "checkbox"]
        self.assertTrue(row["checked"])
        self.assertEqual(row["label"], "Low tide")
        [entry] = [n for n in self.nodes if n["kind"] == "input"]
        self.assertEqual(entry["value"], "")
        self.send("Clear completed")
        self.assertFalse(any(n["kind"] == "checkbox" for n in self.nodes))

    def test_installed_apps(self):
        root = Path("/opt/meridian")
        sys.path.insert(0, str(root))
        try:
            from registry import APPS
        finally:
            sys.path.pop(0)

        installed = root / "apps"
        panels = {a["id"]: a["title"] for a in APPS if a["kind"] in ("panel", "saved")}
        self.assertEqual({p.name for p in installed.iterdir()}, set(panels))
        for path in (root, root / "registry.py", root / "apps.json", installed,
                     *installed.rglob("*")):
            self.assertFalse(path.is_symlink(), path)
            self.assertEqual(path.stat().st_uid, 0, path)
            self.assertEqual(path.stat().st_mode & 0o022, 0, path)
        for name, title in panels.items():
            with self.subTest(name=name):
                directory = installed / name
                self.assertEqual(list(directory.iterdir()), [directory / "main.luau"])
                self.start(name, title)
                self.doCleanups()

    def test_split(self):
        self.start("split")
        self.send(value="12")
        self.result("$6.00")
        self.assertNotIn("state", self.scene)
        self.send(value="12.01")
        self.result("$6.00")
        self.assertIn("1 person pays $6.01", [n.get("text") for n in self.nodes])
        self.send("+")
        self.send(value=".01")
        self.result("$0.00")
        self.assertIn("1 person pays $0.01", [n.get("text") for n in self.nodes])
        for bad in ("1.234", "-0.01", "NaN", "1000000"):
            self.send(value=bad)
            self.result("—")
        self.send("−")
        self.send("−")
        self.send("−", rejected=True)
        self.send(value="$999999.99")
        self.result("$999999.99")
        self.doCleanups()
        self.start("split")
        self.result("—")
        self.send(value="12")
        self.result("$6.00")

    def test_unknown_id(self):
        unknown = "missing"
        while (Path("/opt/meridian/apps") / unknown).exists():
            unknown += "x"
        for args in ([], ["notes"], ["files"], ["shell"], ["shutdown"], [unknown],
                     ["../convert"], ["../tasks"], ["convert/."], ["/opt/meridian/apps/split"],
                     [""], ["Split"], ["split "], ["a" * 25], ["split", "tasks"]):
            with self.subTest(args=args):
                proc = subprocess.run([WORKER, *args], input=b"", capture_output=True, timeout=5)
                self.assertNotEqual(proc.returncode, 0)
                self.assertEqual(proc.stdout, b"")


if __name__ == "__main__":
    unittest.main()
