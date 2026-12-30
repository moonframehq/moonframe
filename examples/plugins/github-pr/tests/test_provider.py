"""Unit and protocol tests for the github-pr process provider."""

from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import textwrap
import unittest

PLUGIN_DIR = Path(__file__).resolve().parents[1]
PROVIDER_DIR = PLUGIN_DIR / "providers" / "github-pr"
PROVIDER_SCRIPT = PROVIDER_DIR / "github_pr.py"
PUBLISHED_JSON = PROVIDER_DIR / "published.json"

spec = importlib.util.spec_from_file_location("github_pr", PROVIDER_SCRIPT)
github_pr = importlib.util.module_from_spec(spec)
assert spec.loader is not None
spec.loader.exec_module(github_pr)


def packet(msg, sender=github_pr.OWNER):
    return {"from": sender, "message": msg}


SAMPLE_GH_PR = {
    "number": 412,
    "title": "Add GitHub PR status plugin for Simple",
    "url": "https://github.com/moonframehq/moonframe/pull/412",
    "state": "OPEN",
    "isDraft": False,
    "baseRefName": "main",
    "headRefName": "feat/github-pr-plugin",
    "headRefOid": "0123456789abcdef0123456789abcdef01234567",
    "mergeable": "MERGEABLE",
    "mergeStateStatus": "CLEAN",
    "reviewDecision": "APPROVED",
    "additions": 240,
    "deletions": 12,
    "statusCheckRollup": [
        {
            "__typename": "CheckRun",
            "name": "test",
            "workflowName": "CI",
            "status": "COMPLETED",
            "conclusion": "SUCCESS",
            "detailsUrl": "https://github.com/moonframehq/moonframe/actions/runs/1",
        },
        {
            "__typename": "CheckRun",
            "name": "clippy",
            "workflowName": "CI",
            "status": "COMPLETED",
            "conclusion": "FAILURE",
            "detailsUrl": "https://github.com/moonframehq/moonframe/actions/runs/2",
        },
        {
            "__typename": "StatusContext",
            "context": "deploy/preview",
            "state": "PENDING",
            "description": "Building",
            "targetUrl": "https://preview.example.com/412",
        },
    ],
}

SAMPLE_GH_LIST = [
    {
        "number": 412,
        "title": "Add GitHub PR status plugin for Simple",
        "url": "https://github.com/moonframehq/moonframe/pull/412",
        "isDraft": False,
        "headRefName": "feat/github-pr-plugin",
        "baseRefName": "main",
        "mergeStateStatus": "CLEAN",
        "reviewDecision": "APPROVED",
        "statusCheckRollup": [],
    },
    {
        "number": 408,
        "title": "Tighten sidebar spacing",
        "url": "https://github.com/moonframehq/moonframe/pull/408",
        "isDraft": False,
        "headRefName": "fix/sidebar-spacing",
        "baseRefName": "main",
        "mergeStateStatus": "CLEAN",
        "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": [
            {"__typename": "CheckRun", "name": "ci", "status": "COMPLETED", "conclusion": "SUCCESS"},
        ],
    },
]


class GithubPrProviderUnitTests(unittest.TestCase):
    def make_repo(self) -> Path:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        repo = Path(tmp.name) / "repo"
        repo.mkdir()
        (repo / ".git").mkdir()
        return repo

    def test_ignores_untrusted_senders_and_invalid_messages(self):
        published = []
        provider = github_pr.Provider(published.append, locate_gh=lambda: "/usr/bin/gh")
        for sender in ("", "window-1", "other/github-pr", "github-pr#shown", None):
            provider.receive(packet({"inspect": "/tmp"}, sender))
        for bad in (None, [], "refresh", {}, {"inspect": "/tmp", "shell": "id"}, {"exec": "ls"}):
            provider.receive(packet(bad))
        self.assertEqual(published, [])

    def test_path_validation_rejects_unsafe_and_non_git_paths(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        plain_dir = Path(tmp.name) / "plain"
        plain_dir.mkdir()
        for bad in ("", "relative/path", "/tmp/a\x00b", "/nonexistent/worktree", str(plain_dir)):
            resolved, err = github_pr.validate_worktree_path(bad)
            self.assertIsNone(resolved)
            self.assertTrue(err)

        repo = self.make_repo()
        nested = repo / "sub" / "dir"
        nested.mkdir(parents=True)
        resolved, err = github_pr.validate_worktree_path(str(nested))
        self.assertIsNone(err)
        self.assertEqual(resolved, nested.resolve())

    def test_normalizes_checks_order_and_can_merge(self):
        pr = github_pr.normalize_pr(SAMPLE_GH_PR)
        assert pr is not None
        # Sorted: failed first, then pending, then passed.
        self.assertEqual([c["state"] for c in pr["checks"]], ["failed", "pending", "passed"])
        self.assertEqual(pr["checks"][0]["name"], "CI / clippy")
        self.assertEqual(pr["checks_summary"], {
            "total": 3, "passed": 1, "failed": 1, "pending": 1, "skipped": 0, "cancelled": 0,
        })
        self.assertFalse(pr["can_merge"])

        # Passing clean PR is mergeable.
        clean = dict(SAMPLE_GH_PR)
        clean["statusCheckRollup"] = [SAMPLE_GH_PR["statusCheckRollup"][0]]
        ready = github_pr.normalize_pr(clean)
        assert ready is not None
        self.assertTrue(ready["can_merge"])

        # Draft, conflicting, behind, review_required, or changes_requested block merge.
        for patch in (
            {"isDraft": True},
            {"mergeable": "CONFLICTING", "mergeStateStatus": "DIRTY"},
            {"mergeStateStatus": "BEHIND"},
            {"reviewDecision": "REVIEW_REQUIRED"},
            {"reviewDecision": "CHANGES_REQUESTED"},
        ):
            variant = dict(clean, **patch)
            norm = github_pr.normalize_pr(variant)
            assert norm is not None
            self.assertFalse(norm["can_merge"], f"should not be mergeable for {patch}")

    def test_missing_gh_and_unauthenticated_degrade_cleanly(self):
        repo = self.make_repo()
        published = []
        provider = github_pr.Provider(published.append, locate_gh=lambda: None)
        provider.receive(packet({"inspect": str(repo)}))
        self.assertEqual(len(published), 1)
        self.assertFalse(published[0]["available"])
        self.assertEqual(published[0]["error_kind"], "missing_gh")

        published.clear()

        def unauth_runner(_gh, _args, _cwd, _timeout):
            return 4, "", "To get started with GitHub CLI, please run: gh auth login"

        provider = github_pr.Provider(published.append, runner=unauth_runner, locate_gh=lambda: "/usr/bin/gh")
        provider.receive(packet({"inspect": str(repo)}))
        self.assertFalse(published[-1]["available"])
        self.assertEqual(published[-1]["error_kind"], "unauthenticated")

    def test_no_pr_on_branch_still_returns_other_open_prs(self):
        repo = self.make_repo()
        published = []

        def runner(_gh, args, _cwd, _timeout):
            if args[:2] == ["pr", "view"]:
                return 1, "", 'no pull requests found for branch "feat/new"'
            if args[:2] == ["pr", "list"]:
                return 0, json.dumps(SAMPLE_GH_LIST), ""
            raise AssertionError(f"unexpected args: {args}")

        provider = github_pr.Provider(published.append, runner=runner, locate_gh=lambda: "/usr/bin/gh")
        provider.receive(packet({"inspect": str(repo)}))
        final = published[-1]
        self.assertTrue(final["available"])
        self.assertNotIn("pr", final)
        self.assertEqual([p["number"] for p in final["other_prs"]], [412, 408])

    def test_inspect_filters_current_pr_from_other_prs(self):
        repo = self.make_repo()
        published = []

        def runner(_gh, args, _cwd, _timeout):
            if args[:2] == ["pr", "view"]:
                return 0, json.dumps(SAMPLE_GH_PR), ""
            if args[:2] == ["pr", "list"]:
                return 0, json.dumps(SAMPLE_GH_LIST), ""
            raise AssertionError(f"unexpected args: {args}")

        provider = github_pr.Provider(published.append, runner=runner, locate_gh=lambda: "/usr/bin/gh")
        provider.receive(packet({"inspect": str(repo)}))
        self.assertTrue(published[0]["loading"])
        final = published[-1]
        self.assertFalse(final["loading"])
        self.assertEqual(final["pr"]["number"], 412)
        self.assertEqual([p["number"] for p in final["other_prs"]], [408])

        # Published keys stay a subset of the documented schema.
        schema_keys = set(json.loads(PUBLISHED_JSON.read_text()).keys())
        self.assertTrue(set(final.keys()) <= schema_keys | {"reason", "error_kind", "busy", "notice", "error", "merge_fallback"})

    def test_merge_validates_inputs_and_handles_success_and_failure(self):
        repo = self.make_repo()
        calls = []
        published = []

        def runner(_gh, args, _cwd, _timeout):
            calls.append(args)
            if args[:2] == ["pr", "merge"]:
                return 0, "", ""
            if args[:2] == ["pr", "view"]:
                merged = dict(SAMPLE_GH_PR, state="MERGED")
                return 0, json.dumps(merged), ""
            return 0, "[]", ""

        provider = github_pr.Provider(published.append, runner=runner, locate_gh=lambda: "/usr/bin/gh")
        # Reject bool PR number, invalid method, invalid SHA.
        provider.receive(packet({"merge": {"path": str(repo), "number": True}}))
        provider.receive(packet({"merge": {"path": str(repo), "number": 412, "method": "--admin"}}))
        provider.receive(packet({"merge": {"path": str(repo), "number": 412, "head_oid": "not-a-sha!"}}))
        self.assertEqual(calls, [])

        # Valid merge runs with argument array and re-inspects with notice.
        provider.receive(packet({
            "merge": {
                "path": str(repo),
                "number": 412,
                "method": "squash",
                "head_oid": SAMPLE_GH_PR["headRefOid"],
            },
        }))
        self.assertEqual(
            calls[0],
            ["pr", "merge", "412", "--squash", "--match-head-commit", SAMPLE_GH_PR["headRefOid"]],
        )
        self.assertEqual(published[-1]["pr"]["state"], "merged")
        self.assertEqual(published[-1]["notice"], "Merged #412.")

        # Failing merge preserves PR state and sets merge_fallback.
        def failing_runner(_gh, args, _cwd, _timeout):
            if args[:2] == ["pr", "merge"]:
                return 1, "", "GraphQL: Pull Request is not mergeable"
            return 0, "{}", ""

        provider._run = failing_runner
        provider.receive(packet({"merge": {"path": str(repo), "number": 412, "method": "merge"}}))
        self.assertEqual(published[-1]["error"], "GraphQL: Pull Request is not mergeable")
        self.assertTrue(published[-1]["merge_fallback"])
        self.assertEqual(published[-1]["pr"]["number"], 412)

    def test_real_process_stays_idle_then_inspects_clears_and_exits_on_eof(self):
        repo = self.make_repo()
        with tempfile.TemporaryDirectory() as bin_dir:
            fake_gh = Path(bin_dir) / "gh"
            fake_gh.write_text(
                "#!/usr/bin/env python3\n"
                + textwrap.dedent(
                    f"""
                    import json, sys
                    args = sys.argv[1:]
                    if args[:2] == ["pr", "view"]:
                        print(json.dumps({SAMPLE_GH_PR!r}))
                        sys.exit(0)
                    if args[:2] == ["pr", "list"]:
                        print(json.dumps({SAMPLE_GH_LIST!r}))
                        sys.exit(0)
                    sys.stderr.write("unexpected args\\n")
                    sys.exit(1)
                    """
                )
            )
            fake_gh.chmod(0o755)
            env = {**os.environ, "GH_BIN": str(fake_gh)}
            with subprocess.Popen(
                ["python3", "-I", "-S", "-B", str(PROVIDER_SCRIPT)],
                cwd=PROVIDER_DIR,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                bufsize=0,
                env=env,
            ) as proc:
                assert proc.stdin is not None and proc.stdout is not None

                def send(msg, sender=github_pr.OWNER):
                    proc.stdin.write(json.dumps(packet(msg, sender)).encode() + b"\n")

                def receive():
                    self.assertTrue(select.select([proc.stdout], [], [], 5)[0])
                    return json.loads(proc.stdout.readline())

                try:
                    # Silent when idle, on junk, and on untrusted senders.
                    proc.stdin.write(b"not json\n")
                    send({"inspect": str(repo)}, sender="window-1")
                    self.assertFalse(select.select([proc.stdout], [], [], 0.2)[0])

                    # Inspect publishes loading then final PR snapshot.
                    send({"inspect": str(repo)})
                    first = receive()
                    self.assertTrue(first["loading"])
                    second = receive()
                    self.assertFalse(second["loading"])
                    self.assertEqual(second["pr"]["number"], 412)
                    self.assertEqual([p["number"] for p in second["other_prs"]], [408])

                    # Clear resets snapshot without invoking gh.
                    send({"clear": True})
                    cleared = receive()
                    self.assertTrue(cleared["available"])
                    self.assertNotIn("pr", cleared)
                    self.assertEqual(cleared["other_prs"], [])

                    proc.stdin.close()
                    self.assertEqual(proc.wait(timeout=5), 0)
                finally:
                    if proc.poll() is None:
                        proc.kill()

    def test_symlinked_checkout_keeps_requested_path_and_reset_clears_stale_pr(self):
        repo = self.make_repo()
        with tempfile.TemporaryDirectory() as link_parent:
            link_path = Path(link_parent) / "linked-repo"
            link_path.symlink_to(repo)
            published: list[dict] = []
            seen_cwds: list[Path] = []

            def runner(_gh, args, cwd, _timeout):
                seen_cwds.append(cwd)
                if args[:2] == ["pr", "view"]:
                    return 0, json.dumps(SAMPLE_GH_PR), ""
                return 0, "[]", ""

            provider = github_pr.Provider(published.append, runner=runner, locate_gh=lambda: "/usr/bin/gh")
            provider.receive(packet({"inspect": str(link_path)}))
            self.assertEqual(published[-1]["path"], str(link_path))
            self.assertEqual(seen_cwds[0], repo.resolve())
            self.assertEqual(published[-1]["pr"]["number"], 412)

            # Reset drops the previous branch's PR in the loading snapshot.
            published.clear()
            provider.receive(packet({"inspect": str(link_path), "force": True, "reset": True}))
            self.assertTrue(published[0]["loading"])
            self.assertNotIn("pr", published[0])
            self.assertEqual(published[-1]["path"], str(link_path))


if __name__ == "__main__":
    unittest.main()
