"""Selection contracts, including real workspaces and the workflow interface."""
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest import mock

from framework import command
from plan import (MAC, MACOS_LABEL, PACKAGE, PRODUCTS, RELEASED, ROOT, STANDALONE, TEST_PRODUCTS, TYPED, consumers,
                  for_pull_request, luau_app, plan, required_jobs, tested_plugin, without_packages)


def selected(*paths):
    jobs = plan(paths)
    return set(jobs["smoke"]) | {row["app"] for row in jobs["products"]}


class Selection(unittest.TestCase):
    def test_docs(self):
        for path in ("plans/tailor.md", "README.md", "docs/screenshots/app.png", "apps/moonmap/README.md"):
            self.assertFalse(any(plan([path]).values()), path)

    def test_site_is_independent(self):
        self.assertEqual([k for k, v in plan(["website/site/apps/index.html"]).items() if v], ["site"])
        for path in ("docs/wasm-providers.md", "website/tools/wasm-guide.py",
                     "website/site/docs/wasm-providers/index.html"):
            self.assertTrue(plan([path])["guide"])

    def test_example_isolated(self):
        jobs = plan(["examples/relay/main.luau", "website/site/img/relay.webp"])
        self.assertEqual(jobs["examples"], ["relay"])
        self.assertTrue(jobs["ui"] and jobs["site"])
        self.assertFalse(jobs["build"] or jobs["products"] or jobs["providers"])

    def test_a_plugin_with_its_own_tests_builds_no_framework(self):
        for path in ("mods/notes/main.luau", "tests/notes.luau", "moonframe.toml"):
            jobs = plan([f"examples/plugins/notes/{path}"])
            self.assertEqual(jobs["plugins"], ["notes"], path)
            self.assertEqual(required_jobs(jobs, "pull_request"), ["repository", "ui"], path)
        jobs = plan(["examples/plugins/weather/providers/weather/src/lib.rs"])
        self.assertEqual((jobs["plugins"], jobs["provider_dirs"]), (["weather"], ["examples/plugins/weather"]))
        self.assertEqual(required_jobs(jobs, "pull_request"), ["lint", "repository", "ui"])
        self.assertFalse(any(plan(["examples/plugins/README.md"]).values()))
        # It ships with the app, but for its tests.
        self.assertEqual(set(plan(["examples/plugins/notes/moonframe.toml"], release=True)["package"]), PACKAGE)
        self.assertFalse(plan(["examples/plugins/notes/tests/notes.luau"], release=True)["package"])
        # The crates' own tests cover it beside a change to them.
        self.assertTrue(plan(["examples/plugins/notes/moonframe.toml", "crates/moonframe-core/src/lib.rs"])["build"])

    def test_a_plugin_the_crates_read_or_without_tests_has_theirs_run(self):
        # Compiled into a crate, opened by a crate's test, and in neither.
        for name in ("memories", "caffeine", "tic-tac-toe"):
            self.assertTrue(plan([f"examples/plugins/{name}/moonframe.toml"])["build"], name)
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            for name in ("read", "opened", "alone"):
                (root / "examples/plugins" / name / "tests").mkdir(parents=True)
            (root / "crates/one").mkdir(parents=True)
            (root / "crates/one/lib.rs").write_text('include_str!("../../examples/plugins/read/a.toml"); simple("opened");')
            for command in (["init", "-q"], ["add", "."]):
                subprocess.run(["git", *command], cwd=root, check=True)
            with mock.patch("plan.ROOT", root):
                tested_plugin.cache_clear()
                self.assertEqual([tested_plugin(name) for name in ("read", "opened", "alone", "gone")],
                                 [False, False, True, False])
            tested_plugin.cache_clear()

    def test_tooling_does_not_trigger_unrelated_app_builds(self):
        for file in ["scripts/sealed_plan.py", "scripts/tabbench.py", "scripts/ci-runner-job-started.sh",
                     "scripts/ci-runner-job-completed.sh", "app/providers/audio/published.json",
                     ".github/workflows/ci.yml"]:
            self.assertFalse(plan([file])["products"], file)
        self.assertEqual(plan(["scripts/embed-dylibs.sh"])["package"], ["macos"])

    def test_lint_steps_follow_their_inputs(self):
        rust = "crates/moonframe-core/src/lib.rs"
        self.assertFalse(plan([rust])["types"] or plan([rust])["t3"])
        self.assertTrue(plan(["app/providers/t3/t3.py"])["t3"])
        self.assertTrue(plan([rust, "examples/relay/main.luau"])["types"])
        self.assertTrue(plan(["scripts/luau-types.py"])["types"])

    def test_product_platforms(self):
        for app, product in TEST_PRODUCTS.items():
            jobs = plan([f"apps/{app}/src/main.rs"])
            self.assertFalse(jobs["build"] or jobs["rune"] or jobs["features"])
            self.assertEqual(jobs["products"], [
                {"app": app, "runner": runner, "task": "test"} for runner in product.runners])

    def test_mixed_changes_are_additive_and_order_independent(self):
        files = ["apps/moonmap/main.luau", "apps/moonmap/src/lib.rs", "apps/moonmux/app/main.luau"]
        jobs = plan(files)
        self.assertEqual(jobs, plan(reversed(files)))
        self.assertEqual(selected(*files), {"moonmap", "moonmux"})
        self.assertEqual(jobs["smoke"], ["moonmux"])
        self.assertEqual({row["app"] for row in jobs["products"]}, {"moonmap"})

    def test_rename_across_products(self):
        self.assertEqual(selected("apps/moonmail/Cargo.toml", "apps/msgvault/Cargo.toml"),
                         {"moonmail", "msgvault"})

    def test_shared_resources(self):
        self.assertEqual(selected("types/moonframe.d.luau"), TYPED)
        jobs = plan(["app/components/calendar.luau"])
        self.assertTrue(jobs["swift"] and jobs["catalogue"])
        self.assertEqual(jobs["smoke"], sorted(PRODUCTS))
        self.assertFalse(jobs["products"])

    def test_kotlin_runtime_is_independent(self):
        root = "runtimes/moonkotlin/"
        self.assertFalse(any(plan([root + "README.md"]).values()))
        for source in ["src/test/kotlin/SandboxTests.kt", "design/components/fixtures/kit.json"]:
            jobs = plan([root + source])
            self.assertEqual(required_jobs(jobs, "pull_request"), ["kotlin"])
            self.assertFalse(jobs["aar"])
        for source in ["src/main/cpp/jni.cpp", "build.gradle.kts", "design/components/kit.luau"]:
            jobs = plan([root + source])
            self.assertTrue(jobs["aar"] and jobs["kotlin"])
            self.assertFalse(jobs["build"] or jobs["swift"] or jobs["products"])
        self.assertTrue(plan(None, nightly=True)["aar"])

    def test_swift_distribution(self):
        for source in ["Package.swift", "runtimes/moonswift/DistributionTests/PackageTests.swift"]:
            self.assertEqual(required_jobs(plan([source]), "pull_request"), ["repository", "swift"])

    def test_shared_luau_vm(self):
        root = "runtimes/moonswift/Packages/MoonKit/Sources/CLuau/"
        for source in ["luau/VM/src/lapi.cpp", "include/lua.h", "include/luaconf.h"]:
            jobs = plan([root + source])
            self.assertEqual(required_jobs(jobs, "pull_request"), ["kotlin", "swift"])
            self.assertTrue(jobs["aar"])
        for source in [root + "include/moon.h", "app/components/button.luau", "conformance/counter.luau"]:
            self.assertFalse(plan([source])["kotlin"])

    def test_transitive_dependencies(self):
        self.assertEqual(selected("crates/moonframe-notes/src/lib.rs"), {"moonbase"})
        html = plan(["crates/moonframe-html/src/lib.rs"])
        self.assertIn({"app": "moonmail", "runner": MAC, "task": "test"}, html["products"])
        self.assertEqual(selected("crates/moonframe-core/src/lib.rs"), set(PRODUCTS))
        jobs = plan(["crates/moonframe-core/src/lib.rs"])
        self.assertFalse(jobs["products"])
        self.assertIn("smoke", required_jobs(jobs, "pull_request"))
        self.assertTrue(plan(["crates/moonframe-audio/src/lib.rs"])["rune"])
        self.assertFalse(selected("crates/moonframe-rune/src/lib.rs"))
        self.assertFalse(plan(["crates/moonframe-rune/src/lib.rs"])["features"])

    def test_audits_are_scoped(self):
        shared = plan(["deny.toml"])
        self.assertEqual(set(shared["audits"]), {"framework", "providers", "standalone"})
        self.assertFalse(shared["products"] or shared["build"])
        self.assertEqual(plan(["Cargo.lock"])["audits"], ["framework"])
        self.assertEqual(plan(["app/providers/system/Cargo.lock"])["audits"], ["providers"])
        self.assertEqual(plan(["apps/moonmap/crates/moonmap-core/Cargo.toml"])["audits"], ["framework"])
        self.assertTrue(plan(["apps/moonmail/crates/moonmail-network/src/sync.rs"])["mail"])
        self.assertFalse(plan(["apps/moonmail/crates/moonmail-app/app/main.luau"])["mail"])

    def test_release_platform_selection(self):
        jobs = plan(["scripts/release/sign-macos.sh"])
        self.assertEqual(jobs["package"], ["macos"])
        self.assertFalse(jobs["build"] or jobs["products"])
        self.assertEqual(set(plan(["scripts/stage-app.sh"])["package"]), PACKAGE)
        self.assertEqual(plan(["apps/moonmap/scripts/release/package-macos.sh"])["products"],
                         [{"app": "moonmap", "task": "package", "runner": MAC}])
        self.assertEqual(selected("scripts/release/version.sh"), RELEASED)
        for path in ("scripts/release/make-dmg.sh", "scripts/draw-dmg-background.swift", "assets/macos/dmg/settings.py"):
            with self.subTest(path):
                jobs = plan([path])
                self.assertEqual(jobs["package"], ["macos"])
                self.assertEqual(jobs["products"],
                                 [{"app": app, "task": "package", "runner": MAC} for app in sorted(RELEASED - STANDALONE.keys())])

    def pull_request(self, result, *labels):
        """What a pull request with `labels` checks, and whether it asked."""
        with mock.patch("plan.api", return_value="".join(f"{label}\n" for label in labels)) as api, \
                mock.patch.dict("os.environ", NUMBER="7"), mock.patch("builtins.print"):
            return for_pull_request(result), api.called

    def test_a_pull_request_packages_for_macos_only_with_the_label(self):
        everything = plan(None)
        jobs, _ = self.pull_request(everything, "rust")
        self.assertEqual(jobs["package"], ["linux", "windows"])
        self.assertEqual([row for row in everything["products"] if row not in jobs["products"]],
                         [{"app": app, "task": "package", "runner": MAC} for app in sorted(RELEASED)])
        self.assertEqual({key for key in jobs if jobs[key] != everything[key]}, {"package", "products"})
        self.assertEqual(self.pull_request(everything, "rust", MACOS_LABEL), (everything, True))
        # The gate does not wait for what was left out.
        jobs, _ = self.pull_request(plan(["scripts/release/sign-macos.sh"]))
        self.assertEqual(required_jobs(jobs, "pull_request"), ["repository"])
        # Nothing to leave out: the labels are not fetched.
        jobs = plan(["crates/moonframe/src/lib.rs"])
        self.assertEqual(self.pull_request(jobs), (jobs, False))

    def test_a_bots_pull_request_has_no_macos_jobs(self):
        everything = plan(None)
        with mock.patch.dict(os.environ, BOT="true"):
            jobs, _ = self.pull_request(everything, "rust")
            self.assertEqual((jobs["mac"], jobs["swift"], jobs["package"]), (False, False, ["linux", "windows"]))
            self.assertEqual(jobs["products"], [row for row in everything["products"] if row["runner"] != MAC])
            self.assertEqual({key for key in everything if jobs[key] != everything[key]}, {"package", "products", "swift"})
            self.assertNotIn("swift", required_jobs(jobs, "pull_request"))
            self.assertLessEqual({"checks", "checks-slow", "rune"}, set(required_jobs(jobs, "pull_request")))
            # The label asks for them.
            self.assertEqual(self.pull_request(everything, MACOS_LABEL), (everything, True))
        with mock.patch.dict(os.environ, BOT="false"):
            self.assertNotIn("mac", self.pull_request(everything, "rust")[0])
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertIn("BOT: ${{ github.event.pull_request.user.type == 'Bot' }}", workflow)
        # Every matrix with a Mac in it leaves it out.
        self.assertNotRegex(workflow, r"runner: \[.*macos")
        matrices = re.findall(r"runner: \$\{\{ fromJSON\(needs\.changes\.outputs\.mac == 'false' && '(.*?)' \|\| '(.*?)'\)", workflow)
        self.assertEqual(len(matrices), 3)
        for fewer, every in matrices:
            self.assertEqual(json.loads(fewer), [runner for runner in json.loads(every) if runner != MAC])

    def test_rune_packages_without_macos(self):
        rune = (ROOT / ".github/workflows/package.yml").read_text().split("\n  rune:\n")[1].split("\n    steps:")[0]
        self.assertNotIn("'macos'", re.search(r"(?m)^    if: (.*)$", rune)[1])
        every, fewer = map(json.loads, re.findall(r"'(\[.*?\])'", rune))
        self.assertEqual([target for target in every if target not in fewer], ["aarch64-apple-darwin"])
        self.assertEqual(set(json.loads(re.search(r"'(\{.*?\})'", rune)[1])), set(every))

    def test_ambiguous_diff_and_nightly(self):
        self.assertEqual(plan(["unknown/new-build-tool"]), plan(None))
        self.assertFalse(any(plan([]).values()))
        jobs = plan(None, nightly=True)
        self.assertTrue(jobs["build"] and jobs["swift"] and jobs["rune"] and jobs["features"])
        self.assertFalse(jobs["package"] or jobs["audits"])
        self.assertEqual({r["task"] for r in jobs["products"]}, {"test"})
        self.assertEqual({r["task"] for r in plan(None)["products"]}, {"test", "package"})

    def test_registry_and_locks(self):
        self.assertEqual({p.parent.name for p in ROOT.glob("apps/*/justfile")}, set(PRODUCTS))
        self.assertEqual(consumers()["moonframe"], set(PRODUCTS))
        # One workspace, one lock: a product has neither of its own. A Luau
        # app's Wasm providers build on their own, each with its lock, and so
        # do the plugins a product shows how to write (apps/NAME/plugins).
        def manifests(app, name):
            home = ROOT / "apps" / app
            return [path for path in home.glob(f"**/{name}")
                    if path.relative_to(home).parts[0] != "plugins" and "target" not in path.parts]

        for app in PRODUCTS:
            self.assertFalse(manifests(app, "Cargo.lock"))
            for path in manifests(app, "Cargo.toml"):
                self.assertNotIn("workspace", tomllib.loads(path.read_text()), path)
                self.assertIn(app, consumers()[tomllib.loads(path.read_text())["package"]["name"]])

    def test_lumen_packages_use_only_the_supported_runners(self):
        jobs = plan(["apps/lumen/scripts/release/package.sh"])
        self.assertEqual({row["runner"] for row in jobs["products"] if row["task"] == "package"},
                         {MAC, "ubuntu-24.04", "ubuntu-24.04-arm"})
        self.assertFalse(jobs["package"] or jobs["smoke"])

    def test_standalone_workspaces(self):
        self.assertTrue(PRODUCTS.keys().isdisjoint(STANDALONE))
        for app, product in STANDALONE.items():
            home = ROOT / "apps" / app
            manifest = tomllib.loads((home / "Cargo.toml").read_text())
            self.assertIn("workspace", manifest)
            self.assertEqual(manifest["package"]["name"], product.main)
            self.assertTrue((home / "Cargo.lock").is_file())
            self.assertNotIn(product.main, consumers())
            self.assertFalse(any(plan([f"apps/{app}/docs/preview.png"]).values()))
            self.assertEqual(selected(f"apps/{app}/Cargo.lock"), {app})
            for file in ("Cargo.toml", "Cargo.lock"):
                self.assertEqual(plan([f"apps/{app}/{file}"])["audits"], ["standalone"])

    def test_main_crates(self):
        for app, product in PRODUCTS.items():
            self.assertEqual(consumers()[product.main], {app})

    def test_framework_checks_leave_out_the_apps(self):
        args = command("test", "--all-features")
        for app in PRODUCTS:
            self.assertIn(f"{app}*", args)
        # Both callers go through framework.py rather than list the apps.
        for file in ("justfile", ".github/workflows/ci.yml"):
            text = (ROOT / file).read_text()
            self.assertIn("scripts/ci/framework.py", text)
            self.assertNotIn("--workspace", text)

    def test_workflow_outputs_and_gate(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertEqual(set(re.findall(r"steps\.classify\.outputs\.(\w+)", workflow)), set(plan([])) | {"mac", "required"})
        jobs = set(re.findall(r"^  ([\w-]+):$", workflow.split("\njobs:\n")[1], re.M))
        gate = workflow.split("\n  ci-passed:\n")[1]
        required = set(re.search(r"needs: \[(.+)\]", gate)[1].split(", "))
        self.assertEqual(required, jobs - {"ci-passed", "moonframe-passed", "prune-caches"})
        # What Moonframe is released on: all of it but the products.
        own = workflow.split("\n  moonframe-passed:\n")[1]
        self.assertEqual(set(re.search(r"needs: \[(.+)\]", own)[1].split(", ")), required - {"products", "smoke", "checks-slow"})

    def test_a_replaced_run_lets_go_of_the_queue(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        # A job that runs in a cancelled run keeps the next one waiting.
        self.assertNotRegex(workflow, r"(?m)^    if:.*always\(\)")
        # Closing a pull request joins its group, and starts no job; drafts
        # skip CI until marked ready for review.
        self.assertIn("types: [opened, synchronize, reopened, ready_for_review, closed]", workflow)
        self.assertRegex(workflow, r"group: .*github\.event\.pull_request\.number")
        # Merged, its `github.ref` is main's, which alone cancels nothing.
        self.assertIn("cancel-in-progress: ${{ github.event_name == 'pull_request' ||", workflow)
        for job in ("changes", "ci-passed"):
            body = workflow.split(f"\n  {job}:\n")[1].split("runs-on:")[0]
            self.assertIn("github.event.action != 'closed'", body)
            self.assertIn("github.event.pull_request.draft != true", body)
        self.assertNotIn("DisableRealtimeMonitoring", workflow)
        self.assertIn("uses: ./.github/actions/windows-build-env # zizmor: ignore[self-repository]", workflow)

    def test_mains_runs_take_turns_but_for_their_slow_tests(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        # Not as whole runs, or one's slow tests would hold back the next.
        self.assertRegex(workflow, r"(?m)^  group: .*github\.event_name == 'push' && github\.run_id")
        changes = workflow.split("\n  changes:\n")[1].split("\n  zizmor:\n")[0]
        self.assertIn("group: ci-changes-${{ github.event_name == 'push' && github.run_attempt == 1 && 'main' || github.run_id }}\n"
                      "      cancel-in-progress: true\n", changes)
        # Only while it waits: this job holds no check, and is over before one starts.
        self.assertNotIn("cancel-in-progress: true", workflow.replace(changes, ""))
        # What changed is compared with the last run that passed, once it has its turn.
        self.assertLess(changes.index("run: scripts/ci/wait-for-turn.sh"), changes.index("scripts/ci/plan.py --github"))
        # One replaced while it waits ends cancelled, not failed. Only a push's:
        # a required check that is skipped counts as passed on a pull request.
        self.assertIn("github.event_name == 'push' && needs.changes.result != 'cancelled'",
                      workflow.split("\n  moonframe-passed:\n")[1].split("runs-on:")[0])
        self.assertIn("!(github.event_name == 'push' && needs.changes.result == 'cancelled')",
                      workflow.split("\n  ci-passed:\n")[1].split("runs-on:")[0])

    def turn(self, *looks):
        """wait-for-turn.sh, as run 10: how often it looked again. Each look is
        the other runs, by number: their status, and their jobs that ended."""
        with tempfile.TemporaryDirectory() as directory:
            for number, look in enumerate(looks):
                with open(f"{directory}/runs{number}", "w") as file:
                    json.dump({"workflow_runs": [{"id": run, "run_number": run, "status": status}
                                                 for run, (status, _) in look.items()]}, file)
                for run, (_, ended) in look.items():
                    with open(f"{directory}/jobs{number}-{run}", "w") as file:
                        json.dump({"jobs": [{"name": "Lint", "status": "in_progress"},
                                            *({"name": name, "status": "completed"} for name in ended)]}, file)
            with open(f"{directory}/look", "w") as file:
                file.write("0")
            for name, script in (("gh", """look=$(<"$DIR/look")
asked=$*
case $asked in
  */jobs*) id=${asked#*/runs/}; file=jobs$look-${id%%/*} ;;
  *status=*) file=runs$look; status=${asked#*status=}; status=${status%% *}
    # "moving" is queued at the first question of a look, and then no more.
    now=in_progress; [[ -e $DIR/asked$look ]] || now=queued; touch "$DIR/asked$look" ;;
esac
while [[ $1 != --jq ]]; do shift; done
jq --arg status "${status:-}" --arg now "${now:-}" '(.workflow_runs[]?.status | select(. == "moving")) |= $now | if .workflow_runs then .workflow_runs |= map(select(.status == $status)) else . end' \\
    "$DIR/$file" | jq -r "$2"
"""), ("sleep", 'echo $(($(<"$DIR/look") + 1)) > "$DIR/look"\n')):
                with open(f"{directory}/{name}", "w") as file:
                    file.write("#!/usr/bin/env bash\n" + script)
                os.chmod(f"{directory}/{name}", 0o755)
            subprocess.run(["bash", ROOT / "scripts/ci/wait-for-turn.sh"], check=True, capture_output=True, timeout=30,
                           env=os.environ | {"DIR": directory, "PATH": f"{directory}:{os.environ['PATH']}",
                                             "GITHUB_REPOSITORY": "o/r", "GITHUB_RUN_NUMBER": "10"})
            with open(f"{directory}/look") as file:
                return int(file.read())

    def test_a_run_on_main_waits_for_moonframes_checks_of_the_one_before(self):
        busy, slow = ("in_progress", ["Changes"]), ("in_progress", ["Changes", "Moonframe passed"])
        self.assertEqual(self.turn({}), 0)
        self.assertEqual(self.turn({9: slow}), 0)
        self.assertEqual(self.turn({9: busy}, {9: busy}, {9: slow}), 2)
        self.assertEqual(self.turn({9: busy}, {9: ("completed", ["Changes"])}), 1)
        self.assertEqual(self.turn({9: slow, 8: busy}, {9: slow, 8: slow}), 1)
        self.assertEqual(self.turn({9: ("moving", ["Changes"])}, {9: slow}), 1)
        # Its jobs wait for runners.
        self.assertEqual(self.turn({9: ("queued", ["Changes"])}, {9: slow}), 1)
        # A later one, or one that has yet to take its turn, waits for this.
        self.assertEqual(self.turn({11: busy, 9: ("queued", [])}), 0)

    def test_gate_selects_only_required_jobs(self):
        jobs = plan(["scripts/release/sign-macos.sh"])
        self.assertEqual(required_jobs(jobs, "pull_request"), ["package", "repository"])
        self.assertEqual(required_jobs(plan(["plans/tailor.md"]), "pull_request"), [])
        jobs = plan(["app/providers/system/src/lib.rs"])
        self.assertEqual(jobs["provider_dirs"], ["app"])
        self.assertFalse(jobs["build"] or jobs["providers"])
        self.assertEqual(required_jobs(jobs, "pull_request"), ["lint", "repository"])

    def test_a_stalled_fetch_is_given_up(self):
        for path in (ROOT / ".github/workflows").glob("*.yml"):
            workflow = path.read_text()
            if "actions/checkout@" in workflow:
                env = re.search(r"(?m)^env:\n((?:  .*\n)+)", workflow)[1]
                self.assertIn("GIT_HTTP_LOW_SPEED_LIMIT: '1000'\n  GIT_HTTP_LOW_SPEED_TIME: '60'\n", env, path.name)

    def test_product_recipe_contract(self):
        for app in PRODUCTS:
            recipes = (ROOT / "apps" / app / "justfile").read_text()
            required = {"check", "run", "format-check"}
            if app in TYPED:
                required.add("types")
            for recipe in required:
                self.assertRegex(recipes, rf"(?m)^{recipe}(?: |:)", app)

    def test_moonframe_does_not_wait_for_the_products_or_the_slow_checks(self):
        gate = (ROOT / ".github/workflows/ci.yml").read_text().split("\n  moonframe-passed:\n")[1]
        script = gate.split("run: |", 1)[1].split("\n\n", 1)[0]
        for state, success in (("success", True), ("skipped", False), ("failure", False), (None, False)):
            jobs = {"changes": {"result": "success", "outputs": {"required": '["checks", "checks-slow", "products", "smoke"]'}}}
            if state:
                jobs["checks"] = {"result": state}
            r = subprocess.run(["bash", "-ec", 'JOBS=$1\n' + script, "gate", json.dumps(jobs)], capture_output=True)
            self.assertEqual(r.returncode == 0, success, (state, r.stderr))

    def test_workflow_gate_rejects_missing_and_failed_checks(self):
        gate = (ROOT / ".github/workflows/ci.yml").read_text().split("\n  ci-passed:\n")[1]
        script = gate.split("run: |", 1)[1]
        for state, success in (("success", True), ("skipped", False), ("failure", False),
                               ("cancelled", False), (None, False)):
            jobs = {"changes": {"result": "success", "outputs": {"required": '["products"]'}},
                    "rune": {"result": "skipped"}}
            if state:
                jobs["products"] = {"result": state}
            r = subprocess.run(["bash", "-ec", 'JOBS=$1\n' + script, "gate", json.dumps(jobs)],
                               capture_output=True)
            self.assertEqual(r.returncode == 0, success, (state, r.stderr))

    def test_manual_selection(self):
        command = [sys.executable, "-B", "scripts/ci/product.py", "moonmail", "matrix", "--mode", "package"]
        rows = json.loads(subprocess.check_output(command, cwd=ROOT))
        self.assertEqual(
            rows,
            [{"app": "moonmail", "runner": r, "task": "package"} for r in PRODUCTS["moonmail"].runners],
        )
        # The S/MIME job goes with Moonmail's macOS test, found by its text.
        products = (ROOT / ".github/workflows/products.yml").read_text()
        row = re.search(r"contains\(inputs\.matrix .*, '(.*)'\)", products)[1]
        manual = subprocess.check_output([*command[:-1], "test", "--runner", MAC], cwd=ROOT, text=True)
        self.assertIn(row, manual)
        self.assertIn(row, json.dumps(plan(["apps/moonmail/Cargo.toml"])["products"], separators=(",", ":")))
        self.assertNotIn(row, subprocess.check_output(command, cwd=ROOT, text=True))
        result = subprocess.run([*command, "--runner", "bogus-runner"], cwd=ROOT, capture_output=True)
        self.assertNotEqual(result.returncode, 0)

    def test_globs_scope_tooling_fixtures_and_configs(self):
        for path in ("meridian/river/m10/README.md", "scripts/explorer/agent-trial/trial_host.py",
                     "scripts/perf/attribution/report.py", "runtimes/moondata/README.md",
                     "specs/tla/AcpUndoAndChatHeld.cfg", "design/desktop/files.webp",
                     "docs/screenshots/apps/commonplace-demo.mp4", "apps/moonmail/design/stop-sync/spec.md"):
            jobs = plan([path])
            self.assertFalse(jobs["products"] or jobs["smoke"] or jobs["build"] or jobs["swift"] or jobs["kotlin"], path)
        for path in ("scripts/explorer/authoring/starter.luau", "scripts/explorer/raw/two-inbox.json",
                     "scripts/atlasbench/trace.json", "design/cabinet/atlas/collection.js",
                     "docs/screenshots/document/light.png"):
            jobs = plan([path])
            self.assertTrue(jobs["build"] and jobs["lint"], path)
            self.assertFalse(jobs["products"] or jobs["smoke"] or jobs["swift"] or jobs["kotlin"], path)
        for path in ("runtimes/moondata/provider.py", "runtimes/moondata/session.mjs",
                     "examples/studio/providers/data/data.py"):
            jobs = plan([path])
            self.assertTrue(jobs["lint"] and jobs["moondata"] and jobs["ui"], path)
            self.assertEqual(jobs["examples"], ["studio"], path)
            self.assertFalse(jobs["build"] or jobs["products"] or jobs["smoke"], path)
            self.assertIn("lint", required_jobs(jobs, "pull_request"))
            self.assertIn("ui", required_jobs(jobs, "pull_request"))
        patterns = plan(["patterns/app/main.luau"])
        self.assertTrue(patterns["build"] and patterns["lint"] and patterns["types"])
        self.assertFalse(patterns["products"] or patterns["smoke"] or patterns["swift"])
        self.assertEqual(required_jobs(plan(["rustfmt.toml"]), "push"), ["lint", "repository"])
        self.assertEqual(required_jobs(plan(["taplo.toml"]), "push"), ["lint", "repository"])
        clippy = plan(["clippy.toml"])
        self.assertTrue(clippy["build"] and clippy["lint"])
        self.assertEqual({row["app"] for row in clippy["products"]}, set(TEST_PRODUCTS))
        self.assertEqual({row["task"] for row in clippy["products"]}, {"test"})
        endings = plan([".gitattributes"])
        self.assertTrue(endings["build"] and endings["lint"])
        self.assertFalse(endings["products"] or endings["swift"] or endings["kotlin"])
        ex_provider = plan(["examples/audience/providers/acp/provider.toml"])
        self.assertEqual(ex_provider["examples"], ["audience"])
        self.assertTrue(ex_provider["ui"])
        self.assertFalse(ex_provider["build"] or ex_provider["products"])

    def test_a_luau_app_in_apps_is_checked_as_a_profile(self):
        for path in ("apps/folio/main.luau", "apps/folio/providers/library/provider.toml"):
            jobs = plan([path])
            self.assertEqual(jobs["examples"], ["folio"], path)
            self.assertTrue(jobs["ui"], path)
            self.assertFalse(jobs["build"] or jobs["products"] or jobs["smoke"], path)
        self.assertEqual(plan(["apps/folio/moonframe.toml"])["package"], ["linux", "macos", "windows"])

    def test_a_release_holds_every_app_its_changes_reach(self):
        every = ["linux", "macos", "windows"]
        for path in ("apps/simple/main.luau", "apps/folio/mods/editor/main.luau",
                     "crates/moonframe/src/lib.rs", "app/components/button.luau",
                     "app/providers/t3/t3.py"):
            self.assertEqual(plan([path], release=True)["package"], every, path)
        # A pull request waits for four release builds only for packaging.
        self.assertEqual(plan(["apps/simple/main.luau"])["package"], [])
        # An app no release ships, or the website, builds no bundle.
        for path in ("examples/demo/main.luau", "website/site/index.html", "plans/tailor.md"):
            self.assertEqual(plan([path], release=True)["package"], [], path)

    def test_main_leaves_packages_to_the_release(self):
        everything = plan(None)
        jobs = without_packages(everything)
        self.assertEqual(jobs["package"], [])
        self.assertEqual(jobs["products"], [row for row in everything["products"] if row["task"] == "test"])
        self.assertEqual({key for key in jobs if jobs[key] != everything[key]}, {"package", "products"})
        self.assertNotIn("package", required_jobs(jobs, "push"))

    def test_a_product_not_released_is_checked_and_never_packaged(self):
        for app in set(TEST_PRODUCTS) - RELEASED:
            rows = [row for row in plan(None)["products"] if row["app"] == app]
            self.assertEqual([(row["task"], row["runner"]) for row in rows],
                             [("test", runner) for runner in TEST_PRODUCTS[app].runners])

    def test_every_folder_in_apps_is_a_product_or_a_luau_app(self):
        folders = {p.name for p in (ROOT / "apps").iterdir() if p.is_dir()}
        luau = {name for name in folders if luau_app("apps", name)}
        self.assertEqual(folders - luau, set(TEST_PRODUCTS))
        self.assertFalse(luau & set(TEST_PRODUCTS))

    def test_no_tracked_file_unexpectedly_triggers_full_fallback(self):
        # Only the core CI planner/runner scripts should force a full run.
        allowed_full = {
            "scripts/ci/framework.py",
            "scripts/ci/plan.py",
            "scripts/ci/product.py",
            "scripts/ci/workspace.py",
        }
        full_jobs = plan(None)
        tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")[:-1]
        unexpected = []
        for path in tracked:
            if path in allowed_full or "/__pycache__/" in path:
                continue
            jobs = plan([path])
            if (jobs["products"] == full_jobs["products"] and jobs["swift"]
                    and jobs["kotlin"] and jobs["mail"]):
                unexpected.append(path)
        self.assertEqual(unexpected, [])
