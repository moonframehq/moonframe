"""Run: python3 -B -m unittest discover -s apps/cabinet/providers/developer"""

import hashlib
import os
import queue
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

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

    def trap(self):
        """(command, marker): a filter, hook or diff that leaves `marker` when run."""
        tools = tempfile.TemporaryDirectory()
        self.addCleanup(tools.cleanup)
        marker = os.path.join(tools.name, "ran")
        script = os.path.join(tools.name, "trap.sh")
        with open(script, "w") as f:
            f.write(f"#!/bin/sh\ntouch '{marker}'\nexit 1\n")
        os.chmod(script, 0o755)
        return script, marker

    def filtered(self, name, variable):
        """Change a.txt under a filter driver set by the repository; the marker."""
        script, marker = self.trap()
        self.write(".gitattributes", f"* filter={name}\n")
        run(self.root, "config", f"filter.{name}.{variable}", script)
        run(self.root, "config", f"filter.{name}.required", "true")
        self.write("a.txt", "different\n")
        return marker

    def assert_status_safe(self, marker):
        branch, files, _ = gitx.status(self.root)
        self.assertFalse(os.path.exists(marker), "status ran a command from the repository")
        self.assertIsNotNone(branch)
        self.assertIn("a.txt", [f["path"] for f in files])

    def assert_diff_safe(self, marker):
        diff = gitx.diff(self.root, "a.txt")
        self.assertFalse(os.path.exists(marker), "diff ran a command from the repository")
        self.assertIn("+different", diff["text"])

    def test_clean_filter_status(self):
        self.assert_status_safe(self.filtered("x", "clean"))

    def test_clean_filter_diff(self):
        self.assert_diff_safe(self.filtered("x", "clean"))

    def test_process_filter_status(self):
        self.assert_status_safe(self.filtered("x", "process"))

    def test_process_filter_diff(self):
        self.assert_diff_safe(self.filtered("x", "process"))

    def test_filter_name_with_equals(self):
        # Set in the file: `git config` takes the name, `-c` would split it.
        marker = self.filtered("x.y=z", "clean")
        self.assert_status_safe(marker)
        self.assert_diff_safe(marker)

    def test_included_and_worktree_filters(self):
        script, marker = self.trap()
        self.write(".gitattributes", "a.txt filter=inc\n.gitignore filter=wt\n")
        self.write(".git/more", f"[filter \"inc\"]\n\tclean = {script}\n")
        run(self.root, "config", "include.path", "more")
        run(self.root, "config", "extensions.worktreeConfig", "true")
        run(self.root, "config", "--worktree", "filter.wt.clean", script)
        self.write("a.txt", "different\n")
        self.write(".gitignore", "other.log\n")
        self.assert_status_safe(marker)
        self.assert_diff_safe(marker)
        gitx.diff(self.root, ".gitignore")
        self.assertFalse(os.path.exists(marker))

    def test_config_hook(self):
        # Git 2.54 and later run hooks named in config, whatever core.hooksPath
        # says; a diff of a file whose times alone changed rewrites the index.
        script, marker = self.trap()
        run(self.root, "config", "hook.x=y.command", script)
        run(self.root, "config", "hook.x=y.event", "post-index-change")
        os.utime(os.path.join(self.root, "a.txt"), (1, 1))
        gitx.status(self.root)
        self.assertNotIn("error", gitx.diff(self.root, "a.txt"))
        self.assertFalse(os.path.exists(marker))

    def submodule(self):
        """A submodule `sub` with a changed file and config of its own."""
        with tempfile.TemporaryDirectory() as source:
            run(source, "init", "-q", "-b", "main")
            with open(os.path.join(source, "f"), "w") as f:
                f.write("one\n")
            run(source, "add", ".")
            run(source, "commit", "-q", "-m", "init")
            run(self.root, "-c", "protocol.file.allow=always", "submodule", "--quiet", "add", source, "sub")
        run(self.root, "commit", "-q", "-m", "sub")
        script, marker = self.trap()
        self.write("sub/f", "two\n")
        run(os.path.join(self.root, "sub"), "commit", "-q", "-a", "-m", "two")
        self.write("sub/.gitattributes", "* filter=x\n")
        self.write("sub/f", "owt\n")  # the same size, so git has to read it
        return script, marker

    def test_submodule_filter(self):
        script, marker = self.submodule()
        sub = os.path.join(self.root, "sub")
        run(self.root, "add", "sub")
        run(self.root, "commit", "-q", "-m", "bump")
        run(sub, "config", "filter.x.clean", script)
        self.write("a.txt", "different\n")
        self.assert_status_safe(marker)
        gitx.diff(self.root, "sub")
        self.assertFalse(os.path.exists(marker))

    def test_submodule_inline_diff(self):
        script, marker = self.submodule()
        run(os.path.join(self.root, "sub"), "config", "diff.external", script)
        run(self.root, "config", "diff.submodule", "diff")
        diff = gitx.diff(self.root, "sub")
        self.assertFalse(os.path.exists(marker))
        self.assertIn("+Subproject commit", diff["text"])

    def test_partial_clone_does_not_fetch(self):
        script, marker = self.trap()
        oid = subprocess.run(["git", "rev-parse", "HEAD:a.txt"], cwd=self.root, check=True,
                             capture_output=True, text=True).stdout.strip()
        os.remove(os.path.join(self.root, ".git", "objects", oid[:2], oid[2:]))
        run(self.root, "config", "core.repositoryFormatVersion", "1")
        run(self.root, "config", "extensions.partialClone", "origin")
        run(self.root, "config", "remote.origin.url", self.root)
        run(self.root, "config", "remote.origin.uploadpack", script)
        run(self.root, "config", "protocol.file.allow", "always")
        self.write("a.txt", "different\n")
        self.assert_status_safe(marker)
        self.assertIn("error", gitx.diff(self.root, "a.txt"))
        self.assertFalse(os.path.exists(marker))

    def test_unlistable_config_is_refused(self):
        self.write("a.txt", "different\n")
        self.engine.handle({"inspect": self.root})
        self.assertTrue(self.out[-1]["repo"])
        real, calls = gitx.git, []
        for answer in ((128, b"", False), (-9, b"filter.x.clean\0", True)):
            def fake(cwd, *args, **kwargs):
                calls.append(args[0])
                return answer if args[0] == "config" else real(cwd, *args, **kwargs)
            with mock.patch.object(gitx, "git", fake):
                self.assertIn("error", gitx.diff(self.root, "a.txt"))
                self.engine.handle({"inspect": self.root})
            self.assertFalse(self.out[-1]["repo"])
            self.assertIn("safely", self.out[-1]["error"])
        self.assertFalse({"status", "diff"} & set(calls))

    def test_lfs_files_compare_with_their_pointer(self):
        script, marker = self.trap()
        same, changed = b"same\0", b"changed\0"
        for name, data in (("same.bin", same), ("staged.bin", same), ("changed.bin", b"before\0")):
            self.write(name, "version https://git-lfs.github.com/spec/v1\n"
                             f"oid sha256:{hashlib.sha256(data).hexdigest()}\nsize {len(data)}\n")
        run(self.root, "add", "same.bin", "changed.bin")
        run(self.root, "commit", "-q", "-m", "lfs")
        run(self.root, "add", "staged.bin")
        self.write(".gitattributes", "*.bin filter=lfs\n")
        run(self.root, "config", "filter.lfs.clean", script)
        for name, data in (("same.bin", same), ("staged.bin", same), ("changed.bin", changed)):
            with open(os.path.join(self.root, name), "wb") as f:
                f.write(data)
        _, files, total = gitx.status(self.root)
        self.assertFalse(os.path.exists(marker))
        self.assertEqual({f["path"]: f["xy"] for f in files},
                         {"changed.bin": ".M", "staged.bin": "A.", ".gitattributes": "??"})
        self.assertEqual(total, len(files))
        self.assertFalse(any("index" in f for f in files))

    def test_lfs_reads_stop_at_the_deadline(self):
        path = os.path.join(self.root, "a.txt")
        with mock.patch("builtins.open") as opened:
            self.assertIsNone(gitx.lfs_pointer_id(path, 40, gitx.time.monotonic()))
        opened.assert_not_called()
        # The time runs out during the first read: there is no second one.
        handle = mock.MagicMock()
        handle.__enter__.return_value.read.return_value = b"x"
        with mock.patch("builtins.open", return_value=handle), \
                mock.patch.object(gitx.time, "monotonic", side_effect=[0, 2]):
            self.assertIsNone(gitx.lfs_pointer_id(path, 40, 1))
        self.assertEqual(handle.__enter__.return_value.read.call_count, 1)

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
