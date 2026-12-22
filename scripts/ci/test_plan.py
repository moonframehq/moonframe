"""Selection contracts, including real workspaces and the workflow interface."""
import json
import re
import subprocess
import sys
import tomllib
import unittest

from framework import command
from plan import MAC, PACKAGE, PRODUCTS, ROOT, TYPED, consumers, plan, required_jobs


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

    def test_tooling_does_not_trigger_unrelated_app_builds(self):
        for file in ["scripts/sealed_plan.py", "scripts/tabbench.py", "scripts/ci-runner-job-started.sh",
                     "app/providers/audio/published.json", ".github/workflows/ci.yml"]:
            self.assertFalse(plan([file])["products"], file)
        self.assertEqual(plan(["scripts/embed-dylibs.sh"])["package"], ["macos"])

    def test_lint_steps_follow_their_inputs(self):
        rust = "crates/moonframe-core/src/lib.rs"
        self.assertFalse(plan([rust])["types"] or plan([rust])["t3"])
        self.assertTrue(plan(["app/providers/t3/t3.py"])["t3"])
        self.assertTrue(plan([rust, "examples/relay/main.luau"])["types"])
        self.assertTrue(plan(["scripts/luau-types.py"])["types"])

    def test_product_platforms(self):
        for app, product in PRODUCTS.items():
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
        self.assertEqual(set(shared["audits"]), {"framework", "providers"})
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
        self.assertEqual(selected("scripts/release/version.sh"), set(PRODUCTS))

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
        # One workspace, one lock: an app has neither of its own.
        self.assertFalse([*ROOT.glob("apps/**/Cargo.lock")])
        for app in PRODUCTS:
            for path in (ROOT / "apps" / app).glob("**/Cargo.toml"):
                if "target" not in path.parts:
                    self.assertNotIn("workspace", tomllib.loads(path.read_text()), path)
                    self.assertIn(app, consumers()[tomllib.loads(path.read_text())["package"]["name"]])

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
        self.assertEqual(set(re.findall(r"steps\.classify\.outputs\.(\w+)", workflow)), set(plan([])) | {"required"})
        jobs = set(re.findall(r"^  ([\w-]+):$", workflow.split("\njobs:\n")[1], re.M))
        gate = workflow.split("\n  ci-passed:\n")[1]
        required = set(re.search(r"needs: \[(.+)\]", gate)[1].split(", "))
        self.assertEqual(required, jobs - {"ci-passed", "prune-caches"})

    def test_gate_selects_only_required_jobs(self):
        jobs = plan(["scripts/release/sign-macos.sh"])
        self.assertEqual(required_jobs(jobs, "pull_request"), ["package", "repository"])
        self.assertEqual(required_jobs(jobs, "push"), ["repository"])
        self.assertEqual(required_jobs(plan(["plans/tailor.md"]), "pull_request"), [])
        jobs = plan(["app/providers/system/src/lib.rs"])
        self.assertEqual(jobs["provider_dirs"], ["app"])
        self.assertFalse(jobs["build"] or jobs["providers"])
        self.assertEqual(required_jobs(jobs, "pull_request"), ["lint", "repository"])

    def test_product_recipe_contract(self):
        for app in PRODUCTS:
            recipes = (ROOT / "apps" / app / "justfile").read_text()
            required = {"check", "run", "format-check"}
            if app in TYPED:
                required.add("types")
            for recipe in required:
                self.assertRegex(recipes, rf"(?m)^{recipe}(?: |:)", app)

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
        result = subprocess.run([*command, "--runner", "bogus-runner"], cwd=ROOT, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
