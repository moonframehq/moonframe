"""Run: python3 -B -m unittest discover -s apps/cabinet/providers/developer"""

import os
import queue
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(__file__))

import developer  # noqa: E402
import gitx  # noqa: E402
import sizes  # noqa: E402


def run(cwd, *args):
    env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t",
               GIT_COMMITTER_EMAIL="t@t")
    subprocess.run(["git", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args], cwd=cwd, env=env, check=True, capture_output=True)


class Repo(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = os.path.realpath(self.tmp.name)
        run(self.root, "init", "-q", "-b", "main")
        self.write("a.txt", "one\ntwo\n")
        self.write(".gitignore", "ignored.log\n")
        run(self.root, "add", ".")
        run(self.root, "commit", "-q", "-m", "init")
        self.out = []
        self.opened = []
        self.engine = developer.Engine(lambda s: self.out.append(dict(s)), self.opened.append)

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, name, text):
        path = os.path.join(self.root, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(text)

    def test_status_branch_badges(self):
        self.write("a.txt", "one\nchanged\n")
        self.write("new.txt", "x")
        self.write("sub/deep.txt", "y")
        self.write("ignored.log", "z")
        self.engine.handle({"inspect": self.root})
        s = self.out[-1]
        self.assertTrue(s["repo"])
        self.assertEqual(s["branch"]["head"], "main")
        letters = {f["path"]: f["letter"] for f in s["files"]}
        self.assertEqual(letters["a.txt"], "M")
        self.assertEqual(letters["new.txt"], "?")
        self.assertNotIn("ignored.log", letters)
        self.assertEqual(s["badges"][os.path.join(self.root, "a.txt")], "M")
        self.assertEqual(s["badges"][os.path.join(self.root, "sub")], "?")

    def test_ignored_toggle(self):
        self.write("ignored.log", "z")
        self.engine.handle({"inspect": self.root})
        self.engine.handle({"show_ignored": True})
        self.assertIn("ignored.log", [f["path"] for f in self.out[-1]["files"]])
        self.engine.handle({"show_ignored": False})
        self.assertNotIn("ignored.log", [f["path"] for f in self.out[-1]["files"]])

    def test_diff_tracked_untracked_and_bounds(self):
        self.write("a.txt", "one\n" + "line\n" * 5000)
        self.write("new.txt", "hello\n")
        self.write("bin.dat", "a\0b")
        self.engine.handle({"inspect": self.root})
        self.engine.handle({"diff": "a.txt"})
        d = self.out[-1]["diff"]
        self.assertTrue(d["truncated"])
        self.assertLessEqual(len(d["text"].split("\n")), gitx.DIFF_LINES)
        self.engine.handle({"diff": "new.txt"})
        self.assertIn("+hello", self.out[-1]["diff"]["text"])
        self.engine.handle({"diff": "bin.dat"})
        self.assertTrue(self.out[-1]["diff"]["binary"])
        self.engine.handle({"diff": "../etc/passwd"})
        self.assertIn("error", self.out[-1]["diff"])

    def test_worktrees_and_subfolder(self):
        other = self.root + "-wt"
        run(self.root, "worktree", "add", "-q", "-b", "feat", other)
        self.addCleanup(lambda: subprocess.run(["rm", "-rf", other]))
        self.write("sub/x.txt", "1")
        self.engine.handle({"inspect": os.path.join(self.root, "sub")})
        s = self.out[-1]
        self.assertEqual(s["root"], self.root)
        self.assertEqual({w["branch"] for w in s["worktrees"]}, {"main", "feat"})
        self.assertEqual([w["current"] for w in s["worktrees"]].count(True), 1)

    def test_no_code_runs(self):
        marker = os.path.join(self.root, "pwned")
        script = os.path.join(self.root, "evil.sh")
        self.write("evil.sh", f"#!/bin/sh\ntouch {marker}\n")
        os.chmod(script, 0o755)
        run(self.root, "config", "core.fsmonitor", script)
        run(self.root, "config", "diff.external", script)
        run(self.root, "config", "core.pager", script)
        self.write("a.txt", "different\n")
        self.engine.handle({"inspect": self.root})
        self.engine.handle({"diff": "a.txt"})
        self.assertFalse(os.path.exists(marker))
        self.assertIn("different", self.out[-1]["diff"]["text"])

    def test_open_is_explicit_and_confined(self):
        self.engine.handle({"inspect": self.root})
        self.assertEqual(self.opened, [])
        self.engine.handle({"open": {"path": os.path.join(self.root, "a.txt; rm -rf ~"), "with": "editor"}})
        self.assertFalse(self.out[-1]["opened"]["ok"])
        self.engine.handle({"open": {"path": "/etc/hosts", "with": "editor"}})
        self.assertFalse(self.out[-1]["opened"]["ok"])
        self.engine.handle({"open": {"path": os.path.join(self.root, "a.txt"), "with": "bogus"}})
        self.assertFalse(self.out[-1]["opened"]["ok"])
        self.assertEqual(self.opened, [])
        self.engine.handle({"open": {"path": os.path.join(self.root, "a.txt"), "with": "editor"}})
        self.assertTrue(self.out[-1]["opened"]["ok"])
        argv = self.opened[0]
        self.assertIsInstance(argv, list)
        self.assertEqual(argv[-1], os.path.join(self.root, "a.txt"))

    def test_sizes_and_clear(self):
        self.write("node_modules/p/i.js", "x" * 5000)
        self.engine.handle({"inspect": self.root})
        self.assertIsNone(self.out[-1]["sizes"])  # never automatic
        self.engine.handle("sizes")
        rows = self.out[-1]["sizes"]
        self.assertEqual(rows[0]["name"], "node_modules")
        self.assertGreaterEqual(rows[0]["bytes"], 5000)
        self.engine.handle("clear")
        self.assertFalse(self.out[-1]["repo"])
        self.assertEqual(self.out[-1]["state"], "idle")


class Plain(unittest.TestCase):
    def test_not_a_repo_and_bad_path(self):
        with tempfile.TemporaryDirectory() as d:
            out = []
            engine = developer.Engine(lambda s: out.append(dict(s)))
            engine.handle({"inspect": os.path.realpath(d)})
            self.assertFalse(out[-1]["repo"])
            self.assertEqual(out[-1]["state"], "ready")
            engine.handle({"inspect": "relative"})
            self.assertEqual(out[-1]["error"], "not a folder")

    def test_parse_rename_and_unmerged(self):
        raw = (b"# branch.head main\0# branch.ab +2 -1\0"
               b"2 R. N... 100644 100644 100644 aaa bbb R100 new.txt\0old.txt\0"
               b"? a b.txt\0")
        branch, files = gitx.parse_status(raw)
        self.assertEqual((branch["ahead"], branch["behind"]), (2, 1))
        self.assertEqual(files[0]["path"], "new.txt")
        self.assertEqual(files[0]["from"], "old.txt")
        self.assertEqual(files[1]["path"], "a b.txt")

    def test_drain_coalesces(self):
        q = queue.Queue()
        for p in ("/a", "/b"):
            q.put({"inspect": p})
        out = developer.drain({"inspect": "/0"}, q)
        self.assertEqual(out, [{"inspect": "/b"}])
        q.put("clear")
        self.assertEqual(developer.drain({"inspect": "/c"}, q), ["clear"])

    def test_size_cap_marks_partial(self):
        with tempfile.TemporaryDirectory() as d:
            for i in range(5):
                with open(os.path.join(d, f"f{i}"), "w") as f:
                    f.write("x")
            size, complete = sizes.walk(d, [2, 1e18])
            self.assertFalse(complete)


if __name__ == "__main__":
    unittest.main()
