"""Which runners CI's macOS, ARM Linux and x86 Linux legs take, from ci.yml itself.

Members' code (main, a manual run, and a pull request from a branch here
opened by the owner, a member, or a collaborator) runs on the self-hosted
machines CI_MACOS_RUNNER, CI_LINUX_ARM_RUNNER and CI_LINUX_RUNNER name; a
fork's or a bot's pull request never does, and with the variables unset
nothing does. This runs the `changes` job's "Pick the runners" step and
evaluates the jobs' `runs-on` with GitHub's semantics, where `a && b || c`
yields a value.
"""

import ast
import json
import os
from pathlib import Path
import re
import shlex
import socket
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = (ROOT / ".github/workflows/ci.yml").read_text()
SECTIONS = re.split(r"^  ([a-z0-9-]+):\n", WORKFLOW.split("\njobs:\n", 1)[1], flags=re.M)
JOBS = dict(zip(SECTIONS[1::2], SECTIONS[2::2]))
PRODUCT = (ROOT / ".github/workflows/products.yml").read_text().split("\n  product:\n", 1)[1]
MACOS = '["self-hosted", "macOS", "ARM64", "tart"]'
LINUX_ARM = '["self-hosted", "Linux", "ARM64", "tart-linux"]'
LINUX = '["self-hosted", "Linux", "X64", "mf-linux"]'
# A list of its own, to tell which variable a leg followed.
XCODE = '["self-hosted", "macOS", "ARM64", "tart", "xcode"]'
REPO = "moonframehq/moonframe"


def evaluate(body, context):
    """A GitHub expression's body over `context`; only the subset the
    workflow uses is understood, anything else fails the test."""
    body = body.replace("&&", " and ").replace("||", " or ").replace("!=", " != ")

    def value(node):
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            return node.value
        if isinstance(node, ast.Attribute):
            return context.get(ast.unparse(node), "")
        if isinstance(node, ast.BoolOp):
            result = None
            for operand in node.values:
                result = value(operand)
                if isinstance(node.op, ast.And) and not result:
                    return result
                if isinstance(node.op, ast.Or) and result:
                    return result
            return result
        if isinstance(node, ast.Compare) and len(node.ops) == 1:
            left, right = value(node.left), value(node.comparators[0])
            if isinstance(node.ops[0], ast.Eq):
                return left == right
            if isinstance(node.ops[0], ast.NotEq):
                return left != right
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and len(node.args) <= 2:
            args = [value(a) for a in node.args]
            if node.func.id == "contains" and len(args) == 2:
                return args[1] in args[0]
            if node.func.id == "fromJSON" and len(args) == 1:
                return json.loads(args[0])
            if node.func.id == "toJSON" and len(args) == 1:
                return json.dumps(args[0])
        raise AssertionError(f"Unsupported CI expression: {ast.dump(node)}")

    return value(ast.parse(body.strip(), mode="eval").body)


def step(job, name):
    """The text of `job`'s step called `name`, up to the next step."""
    part = JOBS[job].split(f"      - name: {name}\n", 1)[1]
    return re.split(r"^      - ", part, maxsplit=1, flags=re.M)[0]


def members(context):
    """The step's MEMBERS: whether this run's code is members'."""
    folded = re.search(r"MEMBERS: >-\n((?:            .*\n)+)", step("changes", "Pick the runners"))[1]
    body = re.fullmatch(r"\$\{\{(.*)\}\}", " ".join(folded.split()))[1]
    return "true" if evaluate(body, context) else "false"


def picked(context, macos=MACOS, linux_arm=LINUX_ARM, linux=LINUX, xcode=XCODE):
    """The `changes` job's outputs the step writes, from running it."""
    script = re.search(r"run: \|\n((?:          .*\n|\n)+)", step("changes", "Pick the runners"))[1]
    with tempfile.NamedTemporaryFile("r") as output:
        env = {**os.environ, "MEMBERS": members(context), "MACOS": macos,
               "LINUX_ARM": linux_arm, "LINUX": linux, "XCODE": xcode, "GITHUB_OUTPUT": output.name}
        subprocess.run(["bash", "-c", script], env=env, check=True, capture_output=True)
        lines = output.read().splitlines()
    return {f"needs.changes.outputs.{k}": v for k, v in (line.split("=", 1) for line in lines)}


def runs_on(job, runner, outputs):
    text = re.search(r"^    runs-on: \$\{\{(.*)\}\}$", JOBS[job], flags=re.M)[1]
    return evaluate(text, {**outputs, "matrix.runner": runner})


def product_runs_on(app, task, runner, outputs):
    """products.yml's leg, given the runners ci.yml passes it (`outputs`
    empty: called without them, as a release or a manual run does)."""
    text = re.search(r"^    runs-on: \$\{\{(.*)\}\}$", PRODUCT, flags=re.M)[1]
    return evaluate(text, {"inputs.macos": outputs.get("needs.changes.outputs.macos", ""),
                           "inputs.linux_arm": outputs.get("needs.changes.outputs.linux_arm", ""),
                           "inputs.linux": outputs.get("needs.changes.outputs.linux", ""),
                           "matrix.app": app, "matrix.task": task, "matrix.runner": runner})


def pull_request(association="MEMBER", repo=REPO, user="User"):
    return {
        "github.event_name": "pull_request",
        "github.repository": REPO,
        "github.event.pull_request.head.repo.full_name": repo,
        "github.event.pull_request.user.type": user,
        "github.event.pull_request.author_association": association,
    }


class RunnerChoice(unittest.TestCase):
    def legs(self, context, **variables):
        outputs = picked(context, **variables)
        return {(job, runner): runs_on(job, runner, outputs)
                for job, runners in (("checks", ("macos-15", "ubuntu-24.04")),
                                     ("checks-slow", ("ubuntu-24.04-arm", "windows-2025")),
                                     ("rune", ("macos-15", "ubuntu-24.04")),
                                     ("desktop", ("macos-15", "ubuntu-24.04")),
                                     ("features", ("ubuntu-24.04",)),
                                     ("smoke", ("macos-15",)),
                                     ("swift", ("xcode-27",)))
                for runner in runners}

    def assert_ours(self, context):
        legs = self.legs(context)
        self.assertEqual(legs["checks", "macos-15"], json.loads(MACOS))
        self.assertEqual(legs["rune", "macos-15"], json.loads(MACOS))
        self.assertEqual(legs["smoke", "macos-15"], json.loads(MACOS))
        self.assertEqual(legs["desktop", "macos-15"], json.loads(MACOS))
        self.assertEqual(legs["checks-slow", "ubuntu-24.04-arm"], json.loads(LINUX_ARM))
        for leg in (("checks", "ubuntu-24.04"), ("rune", "ubuntu-24.04"), ("desktop", "ubuntu-24.04"),
                    ("features", "ubuntu-24.04")):
            self.assertEqual(legs[leg], json.loads(LINUX), leg)
        self.assertEqual(legs["swift", "xcode-27"], json.loads(XCODE))
        self.assertEqual(legs["checks-slow", "windows-2025"], "windows-2025")

    def assert_hosted(self, context, **variables):
        for (job, runner), label in self.legs(context, **variables).items():
            self.assertEqual(label, runner, (job, runner))

    def test_members_code_runs_on_our_machines(self):
        self.assert_ours({"github.event_name": "push", "github.repository": REPO})
        self.assert_ours({"github.event_name": "workflow_dispatch", "github.repository": REPO})
        for association in ("OWNER", "MEMBER", "COLLABORATOR"):
            self.assert_ours(pull_request(association))

    def test_forks_bots_and_outsiders_stay_hosted(self):
        self.assert_hosted(pull_request(repo="someone/moonframe"))
        self.assert_hosted(pull_request(repo="someone/moonframe", association="OWNER"))
        self.assert_hosted(pull_request(user="Bot"))
        for association in ("CONTRIBUTOR", "FIRST_TIME_CONTRIBUTOR", "NONE"):
            self.assert_hosted(pull_request(association))

    def test_a_bots_pull_request_loads_the_products_on_linux(self):
        outputs = {**picked(pull_request(user="Bot")), "needs.changes.outputs.mac": "false"}
        self.assertEqual(runs_on("smoke", "", outputs), "ubuntu-24.04")

    def test_other_events_stay_hosted(self):
        for event in ("merge_group", "pull_request_target", "schedule", "workflow_run"):
            self.assert_hosted({**pull_request(), "github.event_name": event})

    def test_unset_variables_leave_everything_hosted(self):
        self.assert_hosted({"github.event_name": "push", "github.repository": REPO}, macos="", linux_arm="", linux="", xcode="")

    def test_swift_waits_for_a_variable_of_its_own(self):
        outputs = picked({"github.event_name": "push"}, xcode="")
        self.assertEqual(runs_on("swift", "", outputs), "xcode-27")
        self.assertEqual(runs_on("smoke", "", outputs), json.loads(MACOS))

    def test_a_malformed_variable_fails_the_step(self):
        with self.assertRaises(subprocess.CalledProcessError):
            picked({"github.event_name": "push"}, macos="self-hosted, macOS")
        for malformed in ('{"label": "tart"}', "[]", "[null]", '[["tart"]]', '[""]', '""', "3"):
            with self.subTest(malformed), self.assertRaises(subprocess.CalledProcessError):
                picked({"github.event_name": "push"}, macos=malformed)

    def test_a_single_label_is_taken(self):
        self.assertEqual(picked({"github.event_name": "push"}, macos='"tart"')["needs.changes.outputs.macos"], '"tart"')

    def test_members_app_tests_run_on_our_machines_but_builds_stay_hosted(self):
        outputs = picked({"github.event_name": "push", "github.repository": REPO})
        self.assertEqual(product_runs_on("moonmap", "test", "macos-15", outputs), json.loads(MACOS))
        self.assertEqual(product_runs_on("moonmap", "test", "ubuntu-24.04-arm", outputs), json.loads(LINUX_ARM))
        self.assertEqual(product_runs_on("moonmail", "test", "macos-15", outputs), json.loads(MACOS))
        # Its S/MIME job needs a disposable Mac.
        smime = PRODUCT.split("\n  smime:\n")[1]
        self.assertIn("\n    runs-on: macos-15\n", smime)
        self.assertIn("test-smime-vm.sh", smime)
        self.assertNotIn("test-smime-vm.sh", PRODUCT.split("\n  smime:\n")[0])
        self.assertEqual(product_runs_on("moonmail", "test", "ubuntu-24.04-arm", outputs), json.loads(LINUX_ARM))
        self.assertEqual(product_runs_on("moonmap", "test", "ubuntu-24.04", outputs), json.loads(LINUX))
        # It times disk writes, which other VMs' builds slow on ours.
        self.assertEqual(product_runs_on("moonmail", "test", "ubuntu-24.04", outputs), "ubuntu-24.04")
        for task in ("build", "package"):
            for runner in ("macos-15", "ubuntu-24.04-arm", "ubuntu-24.04", "windows-2025"):
                self.assertEqual(product_runs_on("moonmap", task, runner, outputs), runner, (task, runner))
        self.assertEqual(product_runs_on("moonmap", "test", "windows-2025", outputs), "windows-2025")

    def test_app_legs_stay_hosted_for_others_and_without_runners(self):
        outsider = picked(pull_request(repo="someone/moonframe"))
        for outputs in (outsider, {}):
            for runner in ("macos-15", "ubuntu-24.04-arm", "ubuntu-24.04"):
                self.assertEqual(product_runs_on("moonmap", "test", runner, outputs), runner)
        passed = re.search(r"uses: ./.github/workflows/products.yml.*\n    with:\n((?:      .*\n)+)",
                           JOBS["products"])[1]
        self.assertIn("macos: ${{ needs.changes.outputs.macos }}", passed)
        self.assertIn("linux_arm: ${{ needs.changes.outputs.linux_arm }}", passed)
        self.assertIn("linux: ${{ needs.changes.outputs.linux }}", passed)

    def test_the_slow_checks_run_the_same_steps(self):
        self.assertIn("\n    steps: &checks-steps\n", JOBS["checks"])
        self.assertIn("\n    steps: *checks-steps\n", JOBS["checks-slow"])

    def test_self_hosted_jobs_clean_their_checkout_and_skip_the_hosted_cache(self):
        for job, text in (("checks", JOBS["checks"]), ("rune", JOBS["rune"]), ("smoke", JOBS["smoke"]),
                          ("desktop", JOBS["desktop"]), ("features", JOBS["features"]), ("swift", JOBS["swift"]),
                          ("product", PRODUCT)):
            self.assertIn("clean: ${{ runner.environment != 'self-hosted' }}", text, job)
            self.assertIn("run: scripts/ci-clean-self-hosted.sh", text, job)
            for cache in re.findall(r"- uses: Swatinem/rust-cache@.*\n(.*)\n", text):
                self.assertEqual(cache.strip(), "if: runner.environment != 'self-hosted'", job)


def hook(event_name, payload, workspace):
    """Runs the runners' job-start hook for an event; whether it let the job
    run."""
    with tempfile.NamedTemporaryFile("w", suffix=".json") as event:
        json.dump(payload, event)
        event.flush()
        env = {**os.environ, "GITHUB_EVENT_NAME": event_name, "GITHUB_EVENT_PATH": event.name,
               "GITHUB_REPOSITORY": REPO, "GITHUB_WORKSPACE": str(workspace)}
        return subprocess.run([ROOT / "scripts/ci-runner-job-started.sh"], env=env,
                              capture_output=True).returncode == 0


def pull_request_event(association="MEMBER", repo=REPO, user="User"):
    return {"pull_request": {"head": {"repo": {"full_name": repo}}, "user": {"type": user},
                             "author_association": association}}


class JobStartHook(unittest.TestCase):
    """A fork's pull request runs its own ci.yml, so the runners apply the
    member rule themselves, and reset what earlier jobs left in .git."""

    def setUp(self):
        self.workspace = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def test_members_code_runs(self):
        self.assertTrue(hook("push", {}, self.workspace))
        self.assertTrue(hook("workflow_dispatch", {}, self.workspace))
        for association in ("OWNER", "MEMBER", "COLLABORATOR"):
            self.assertTrue(hook("pull_request", pull_request_event(association), self.workspace))

    def test_forks_bots_outsiders_and_other_events_are_turned_away(self):
        for payload in (pull_request_event(repo="someone/moonframe"),
                        pull_request_event(repo="someone/moonframe", association="OWNER"),
                        pull_request_event(user="Bot"),
                        pull_request_event("CONTRIBUTOR"), pull_request_event("NONE"), {}):
            self.assertFalse(hook("pull_request", payload, self.workspace), payload)
        for event in ("pull_request_target", "issue_comment", "workflow_run"):
            self.assertFalse(hook(event, pull_request_event(), self.workspace), event)

    def test_what_an_earlier_job_left_in_git_is_reset(self):
        git = lambda *args: subprocess.run(["git", "-C", self.workspace, *args], check=True,
                                           capture_output=True, text=True).stdout.strip()
        git("init", "-q")
        git("remote", "add", "origin", f"https://github.com/{REPO}")
        git("config", "core.fsmonitor", "touch planted")
        git("config", "core.hooksPath", "/tmp")
        (self.workspace / ".git/hooks/post-checkout").write_text("#!/bin/sh\ntouch planted\n")
        self.assertTrue(hook("push", {}, self.workspace))
        self.assertFalse((self.workspace / ".git/hooks").exists())
        self.assertEqual(git("config", "--local", "--list").splitlines(), [
            "core.repositoryformatversion=0", "core.bare=false", f"remote.origin.url=https://github.com/{REPO}"])
        git("status")
        self.assertFalse((self.workspace / "planted").exists())

    def test_a_git_link_is_removed(self):
        (self.workspace / ".git").symlink_to(self.workspace)
        self.assertTrue(hook("push", {}, self.workspace))
        self.assertFalse((self.workspace / ".git").exists(follow_symlinks=False))


class CleanupNeedsTheHook(unittest.TestCase):
    """Our own jobs fail on a runner whose hook is missing or stale, so one
    cannot quietly take forks' work."""

    def cleans(self, hook):
        return self.clean(hook)[0].returncode == 0

    def clean(self, hook, **extra):
        """The cleanup's result, and what it leaves later steps in GITHUB_ENV."""
        with tempfile.TemporaryDirectory() as checkout:
            checkout = Path(checkout)
            (checkout / "scripts").mkdir()
            current = checkout / "scripts/ci-runner-job-started.sh"
            current.write_bytes((ROOT / "scripts/ci-runner-job-started.sh").read_bytes())
            current.chmod(0o755)
            git = ["git", "-C", checkout, "-c", "user.name=CI", "-c", "user.email=ci@example.com"]
            subprocess.run([*git, "init", "-q"], check=True)
            subprocess.run([*git, "add", "."], check=True)
            subprocess.run([*git, "commit", "-q", "--no-gpg-sign", "-m", "checkout"], check=True)
            later = checkout.parent / f"{checkout.name}-env"
            later.touch()
            self.addCleanup(later.unlink)
            env = {**os.environ, "ACTIONS_RUNNER_HOOK_JOB_STARTED": hook(checkout),
                   "GITHUB_ENV": str(later), **extra}
            result = subprocess.run([ROOT / "scripts/ci-clean-self-hosted.sh"], cwd=checkout, env=env,
                                    capture_output=True, text=True)
            return result, later.read_text()

    def test_a_runner_with_the_current_hook_is_cleaned(self):
        self.assertTrue(self.cleans(lambda checkout: str(checkout / "scripts/ci-runner-job-started.sh")))

    def test_a_runner_without_the_current_hook_fails(self):
        self.assertFalse(self.cleans(lambda checkout: ""))
        self.assertFalse(self.cleans(lambda checkout: str(checkout / "missing.sh")))

        def stale(checkout):
            old = checkout.parent / f"{checkout.name}-old-hook.sh"
            self.addCleanup(old.unlink)
            old.write_text("#!/bin/sh\n")
            old.chmod(0o755)
            return str(old)
        self.assertFalse(self.cleans(stale))

    def test_only_the_shared_macs_build_slot_may_follow_the_hook(self):
        slot = ("\n# Serialize jobs only after the repository checks above pass.\n"
                "/usr/bin/python3 -IS /Users/admin/.local/bin/mf-job-slot.py\n")

        def cleans(tail):
            def installed(checkout):
                copy = checkout.parent / f"{checkout.name}-shared-hook.sh"
                self.addCleanup(copy.unlink, missing_ok=True)
                copy.write_text((ROOT / "scripts/ci-runner-job-started.sh").read_text() + tail)
                copy.chmod(0o755)
                return str(copy)
            return self.clean(installed, HOME="/Users/admin")[0].returncode == 0
        self.assertTrue(cleans(slot))
        for tail in (slot + "true\n", slot.replace("admin", "other"), "\ntrue\n"):
            self.assertFalse(cleans(tail), tail)

    def with_wrapper(self, body, **extra):
        """A cleanup on a runner whose RUSTC_WRAPPER is a script of `body`."""
        wrapper = Path(self.enterContext(tempfile.TemporaryDirectory())) / "sccache"
        wrapper.write_text(f"#!/bin/sh\n{body}\n")
        wrapper.chmod(0o755)
        result, later = self.clean(lambda checkout: str(checkout / "scripts/ci-runner-job-started.sh"),
                                   RUSTC_WRAPPER=str(wrapper), **extra)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout, later

    def test_a_compiler_cache_that_is_down_is_left_out_of_the_job(self):
        said, later = self.with_wrapper('echo "sccache: error: Timed out" >&2; exit 2')
        self.assertEqual(later, "RUSTC_WRAPPER=\n")
        self.assertIn("::warning::The compiler cache", said)
        self.assertIn("sccache: error: Timed out", said)

    def test_a_compiler_cache_that_does_not_answer_is_reported(self):
        """The runners' wrapper compiles without it, so the job passes, only
        slower. It stays the job's wrapper: the cache may come back."""
        home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (home / ".config").mkdir()
        sccache = home / ".local/bin/sccache"
        sccache.parent.mkdir(parents=True)
        sccache.write_text('#!/bin/sh\nexec "$@"\n')
        sccache.chmod(0o755)
        settings = home / ".config/sccache-aws.env"
        wrap = (f"HOME={shlex.quote(str(home))} SCCACHE_WRAP_SETTINGS={shlex.quote(str(settings))} "
                f'exec {shlex.quote(str(ROOT / "scripts/ci-sccache-wrap.sh"))} "$@"')
        with socket.socket() as cache:
            cache.bind(("127.0.0.1", 0))
            settings.write_text(f"SCCACHE_ENDPOINT=http://127.0.0.1:{cache.getsockname()[1]}\n")
            said, later = self.with_wrapper(wrap, TMPDIR=str(home), RUNNER_NAME="mini", no_proxy="*")
        self.assertIn("::warning::mini cannot reach the compiler cache", said)
        self.assertEqual(later, "")

    def test_an_earlier_jobs_unanswering_cache_is_not_reported(self):
        tmp = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (tmp / f"sccache-wrap-down-{os.getuid()}").touch()
        self.assertEqual(self.with_wrapper('exec "$@"', TMPDIR=str(tmp)), ("", ""))

    def test_a_working_compiler_cache_is_kept(self):
        self.assertEqual(self.with_wrapper('exec "$@"'), ("", ""))

    def test_a_broken_compiler_is_not_blamed_on_the_cache(self):
        # The job's own build reports it.
        self.assertEqual(self.with_wrapper("exit 2", RUSTC="/missing/rustc"), ("", ""))


class JobCompletedHook(unittest.TestCase):
    """After a job on a VM short of disk, the checkout's build gives space
    back: incremental caches first, then all of target/. It never fails."""

    def setUp(self):
        self.workspace = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.incremental = self.workspace / "target/debug/incremental/moonframe-1"
        self.deps = self.workspace / "target/debug/deps"
        self.incremental.mkdir(parents=True)
        self.deps.mkdir(parents=True)
        (self.deps / "libmoonframe.rlib").write_text("rlib")

    def completed(self, free_gb, workspace=None, path_prefix=None):
        env = {**os.environ, "GITHUB_WORKSPACE": str(workspace or self.workspace),
               "MOONFRAME_CI_AFTER_FREE_GB": free_gb}
        if path_prefix is not None:
            env["PATH"] = f"{path_prefix}{os.pathsep}{env.get('PATH', '')}"
        return subprocess.run([ROOT / "scripts/ci-runner-job-completed.sh"], env=env,
                              capture_output=True, text=True)

    def fake_df(self, body):
        bin_dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        df = bin_dir / "df"
        df.write_text(f"#!/bin/sh\n{body}\n")
        df.chmod(0o755)
        return bin_dir

    def test_enough_disk_keeps_the_build(self):
        self.assertEqual(self.completed("0").returncode, 0)
        self.assertTrue(self.incremental.exists())
        self.assertTrue(self.deps.exists())

    def test_dropping_incremental_caches_keeps_the_rest_of_target(self):
        # Free space starts below the threshold and rises above it once
        # incremental caches are gone, so the rest of target/ stays intact.
        inc_dir = self.workspace / "target/debug/incremental"
        fake_bin = self.fake_df(
            'printf "Filesystem 1024-blocks Used Available Capacity Mounted on\\n"\n'
            f'if [ -d {shlex.quote(str(inc_dir))} ]; then avail=10485760; else avail=31457280; fi\n'
            'printf "/dev/disk 104857600 0 %s 50%% /\\n" "$avail"'
        )
        result = self.completed("25", path_prefix=fake_bin)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(inc_dir.exists())
        self.assertTrue(self.deps.exists())
        self.assertTrue((self.deps / "libmoonframe.rlib").exists())
        self.assertIn("dropped target/'s incremental caches", result.stdout)
        self.assertIn("30 GB free now", result.stdout)

    def test_a_disk_still_short_loses_the_whole_build(self):
        # No disk has this much free, so dropping the caches is not enough.
        result = self.completed("999999999")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.workspace / "target").exists())
        self.assertIn("removed target/", result.stdout)

    def test_a_linked_target_is_left_alone(self):
        elsewhere = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (elsewhere / "target").symlink_to(self.workspace / "target")
        self.assertEqual(self.completed("999999999", elsewhere).returncode, 0)
        self.assertTrue(self.deps.exists())

    def test_it_never_fails_the_job(self):
        self.assertEqual(self.completed("lots").returncode, 0)
        self.assertEqual(self.completed("15", self.workspace / "missing").returncode, 0)
        failing_df = self.fake_df("exit 1")
        result = self.completed("25", path_prefix=failing_df)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stderr, "")
        self.assertTrue(self.incremental.exists())
        self.assertTrue(self.deps.exists())


if __name__ == "__main__":
    unittest.main()
