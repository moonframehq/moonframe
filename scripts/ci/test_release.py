"""What a merge to main releases, at which version, and in what order."""
from importlib.util import module_from_spec, spec_from_file_location
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import tomllib
import unittest
from unittest import mock

from plan import PRODUCTS, RELEASED, ROOT, plan
from release_plan import bundled, in_production, last_release, merges_since, releases, unreleased, waits_for, without_apps

spec = spec_from_file_location("stamp_version", ROOT / "scripts/release/stamp-version.py")
stamp_version = module_from_spec(spec)
spec.loader.exec_module(stamp_version)
spec = spec_from_file_location("app_notes", ROOT / "scripts/release/app-notes.py")
app_notes = module_from_spec(spec)
spec.loader.exec_module(app_notes)


class AppNotes(unittest.TestCase):
    def test_only_what_is_named_for_the_app(self):
        generated = textwrap.dedent("""\
            ## What's Changed
            * Simple: a live map of your disk by @penso in https://github.com/o/r/pull/871
            * Commonplace: a faster test by @penso in https://github.com/o/r/pull/879
            * Fly cards across a board by @penso in https://github.com/o/r/pull/878


            **Full Changelog**: https://github.com/o/r/compare/a...b
            """)
        self.assertEqual(app_notes.app_notes(generated, "Simple"),
                         "* A live map of your disk by @penso in https://github.com/o/r/pull/871")
        self.assertEqual(app_notes.app_notes("", "Simple"), "")

    def test_they_start_from_the_app_s_own_last_release(self):
        tags = ["apps-v1.11.150", "v1.11.150", "simple-v1.11.99", "simple-v1.11.148", "cabinet-v1.12.0"]
        self.assertEqual(app_notes.since("simple", tags), "simple-v1.11.148")
        self.assertEqual(app_notes.since("folio", tags), "apps-v1.11.150")
        self.assertEqual(app_notes.since("folio", []), "")


class ReleasePlan(unittest.TestCase):
    tags = ["v1.9.0", "v1.11.7", "v1.11.43", "v2.0.0-beta.1", "apps-v1.11.43", "vnext",
            *(f"{app}-v0.1.{number}" for app in RELEASED for number in (9, 10))]

    def plan(self, *files, tags=None):
        asked = []
        result = releases(self.tags if tags is None else tags, lambda tag: asked.append(tag) or list(files))
        return result, asked

    def test_the_last_release_is_by_number(self):
        self.assertEqual(last_release(["v"], self.tags), "v1.11.43")
        self.assertEqual(last_release(["moonmap-v"], self.tags), "moonmap-v0.1.10")
        self.assertEqual(last_release(["apps-v", "simple-v"], [*self.tags, "simple-v1.11.9"]), "apps-v1.11.43")
        self.assertEqual(last_release(["apps-v", "simple-v"], [*self.tags, "simple-v1.11.50"]), "simple-v1.11.50")
        self.assertIsNone(last_release(["other-v"], self.tags))

    def test_each_is_compared_with_its_own_last_release(self):
        _, asked = self.plan()
        self.assertEqual(sorted(set(asked)), sorted(["v1.11.43", "apps-v1.11.43", *(f"{app}-v0.1.10" for app in RELEASED)]))

    def test_a_change_releases_what_it_reaches(self):
        for files, framework, apps, products in (
            (["apps/simple/main.luau"], False, ["simple"], []),
            (["apps/simple/moonframe.toml", "apps/simple/style.luau"], False, ["simple"], []),
            (["examples/cairn/main.luau", "apps/folio/main.luau"], False, ["cairn", "folio"], []),
            (["crates/moonframe/src/lib.rs"], True, [], []),
            (["scripts/release/make-dmg.sh"], True, [], []),
            # A plugin Simple ships, and Moonframe too.
            (["examples/plugins/weather/main.luau"], True, ["simple"], []),
            (["apps/lumen/src/main.rs"], False, [], ["lumen"]),
            (["apps/moonmap/crates/moonmap-app/src/main.rs"], False, [], ["moonmap"]),
            (["apps/moonmux/app/main.luau", "apps/simple/main.luau"], False, ["simple"], ["moonmux"]),
            # Checked in CI, but not released.
            (["apps/mooncast/src/main.rs"], False, [], []),
            (["docs/library.md", "website/site/index.html", "apps/moonmap/README.md"], False, [], []),
            ([], False, [], []),
        ):
            with self.subTest(files):
                self.assertEqual(self.plan(*files)[0], (framework, apps, products))

    def test_a_required_package_releases_the_apps_that_hold_it(self):
        _, apps, _ = self.plan("examples/projects/components/code.luau")[0]
        self.assertLessEqual({"simple", "cairn", "lantern"}, set(apps))
        self.assertNotIn("folio", apps)

    def test_an_app_is_compared_with_its_last_release_of_either_kind(self):
        changed = {"apps-v1.11.43": ["apps/simple/main.luau", "apps/folio/main.luau"]}
        for own, apps in (("simple-v1.11.50", ["folio"]), ("simple-v1.11.40", ["folio", "simple"])):
            self.assertEqual(releases([*self.tags, own], lambda tag: changed.get(tag, [])), (False, apps, []))

    def test_a_commit_already_released_has_nothing_left(self):
        with tempfile.TemporaryDirectory() as directory, mock.patch("release_plan.ROOT", Path(directory)), \
                mock.patch("plan.ROOT", Path(directory)):
            def git(*args):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
                                "-c", "core.hooksPath=/dev/null", *args], cwd=directory, check=True, stdout=subprocess.DEVNULL)
            git("init", "-q")
            for number in ("1", "2", "3"):
                Path(directory, "file").write_text(number)
                git("add", "file")
                git("commit", "-qm", number)
                git("tag", f"v{number}")
            self.assertEqual(unreleased("v2"), ["file"])
            git("checkout", "-q", "v2")
            self.assertEqual(unreleased("v2"), [])
            # An old run started again once a later one is out.
            self.assertEqual(unreleased("v3"), [])
            self.assertIsNone(unreleased("v4"))

    def test_an_app_changed_with_moonframe_waits_for_it(self):
        parts = ["apps/simple", "examples/plugins/forum"]
        host = "crates/moonframe/src/settings_window.rs"
        for files, waits in (
            # Simple 1.11.206: a page of Settings the released Moonframe listed twice.
            (["apps/simple/mods/settings-plugins/main.luau", host], True),
            # And a plugin with a permission it did not know.
            (["examples/plugins/forum/moonframe.toml", "crates/moonframe-core/src/workspace/suggest.rs"], True),
            (["apps/simple/main.luau", "app/components/progress.luau"], True),
            # Built into the executable, whatever their kind.
            (["apps/simple/main.luau", "crates/moonframe/src/web_view/host.js"], True),
            (["apps/simple/main.luau", "crates/moonframe-acp/src/guide.md"], True),
            (["apps/simple/main.luau"], False),
            (["apps/simple/main.luau", "crates/moonframe-html/README.md"], False),
            ([host], False),
            (["apps/folio/main.luau", host], False),
            (["apps/simple/main.luau", "crates/moonframe-core/src/tests/simple_update.rs", "docs/plugins.md",
              "crates/moonframe/src/e2e/simple_fit.rs", "crates/moonframe-chat/src/tests.rs",
              "crates/moonframe-core/benches/plugins_bench.rs"], False),
        ):
            with self.subTest(files):
                self.assertEqual(waits_for(parts, [("0 before", ["README.md"]), ("1 it", files)]), "1 it" if waits else None)
        # Two merges that have nothing to do with each other.
        self.assertIsNone(waits_for(parts, [("1 app", ["apps/simple/main.luau"]), ("2 host", [host])]))

    def test_a_merge_counts_with_all_it_brought(self):
        with tempfile.TemporaryDirectory() as directory, mock.patch("release_plan.ROOT", Path(directory)), \
                mock.patch("plan.ROOT", Path(directory)):
            def git(*args):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
                                "-c", "tag.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args],
                               cwd=directory, check=True, stdout=subprocess.DEVNULL)
            git("init", "-q", "-b", "main")
            git("commit", "-q", "--allow-empty", "-m", "released")
            git("tag", "v1.11.1")
            git("switch", "-q", "-c", "topic")
            for name in ("app", "host"):
                Path(directory, name).touch()
                git("add", name)
                git("commit", "-qm", name)
            git("switch", "-q", "main")
            git("merge", "-q", "--no-ff", "-m", "both", "topic")
            [(title, files)] = merges_since("v1.11.1")
            self.assertTrue(title.endswith(" both"), title)
            self.assertEqual(sorted(files), ["app", "host"])

    def test_an_app_on_its_own_takes_no_other_release_name(self):
        names = [app["name"] for app in bundled.apps()]
        self.assertFalse(set(names) & {"apps", *PRODUCTS})
        self.assertFalse([name for name in names if "." in name])

    def test_bundled_apps_that_are_not_out_release_no_moonframe(self):
        tags = ["apps-v1.11.42" if tag.startswith("apps-v") else tag for tag in self.tags]
        changed = {"apps-v1.11.42": ["crates/moonframe/src/lib.rs"]}
        # They may only still be on their way when the next merge lands.
        self.assertEqual(releases(tags, lambda tag: changed.get(tag, [])), (False, [], []))

    def test_a_commit_owes_the_apps_of_its_own_moonframe(self):
        with tempfile.TemporaryDirectory() as directory, mock.patch("release_plan.ROOT", Path(directory)):
            def git(*args):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
                                "-c", "tag.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args],
                               cwd=directory, check=True, stdout=subprocess.DEVNULL)
            git("init", "-q")
            for number in ("1", "2"):
                git("commit", "-q", "--allow-empty", "-m", number)
                git("tag", f"v1.11.{number}")
            # Whenever it is planned: the release of v1.11.2 may be over by then.
            self.assertEqual(without_apps(["v1.11.1", "apps-v1.11.1", "v1.11.2"]), "v1.11.2")
            self.assertIsNone(without_apps(["v1.11.2", "apps-v1.11.2"]))
            # Another commit's, a tag that is not here, and none at all.
            self.assertIsNone(without_apps(["v1.11.1"]))
            self.assertIsNone(without_apps(["v1.11.3"]))
            self.assertIsNone(without_apps([]))

    def test_only_a_release_in_production_counts(self):
        with tempfile.TemporaryDirectory() as directory:
            gh = Path(directory, "gh")
            gh.write_text("""#!/bin/bash
jq -r "${!#}" <<<'[{"tag_name": "v1.11.44", "draft": true, "prerelease": true},
    {"tag_name": "v1.11.43", "draft": false, "prerelease": true},
    {"tag_name": "v1.10.0", "draft": false, "prerelease": false}]'
""")
            gh.chmod(0o755)
            with mock.patch.dict(os.environ, PATH=f"{directory}:{os.environ['PATH']}", GITHUB_REPOSITORY="o/r"):
                self.assertEqual(in_production(), ["v1.10.0"])

    def test_what_was_never_released_is(self):
        names = [app["name"] for app in bundled.apps()]
        self.assertEqual(self.plan(tags=[])[0], (True, names, sorted(RELEASED)))
        # A diff git could not make: release rather than miss a change.
        self.assertEqual(releases(self.tags, lambda tag: None), (True, names, sorted(RELEASED)))


class Version(unittest.TestCase):
    def test_every_manifest_and_the_lock_move_together(self):
        members = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["members"]
        manifests = [path.relative_to(ROOT) for member in members for path in ROOT.glob(f"{member}/Cargo.toml")]
        with tempfile.TemporaryDirectory() as directory:
            lumen = Path("apps/lumen")
            for path in [Path("Cargo.toml"), Path("Cargo.lock"), lumen / "Cargo.toml", lumen / "Cargo.lock", *manifests]:
                (Path(directory) / path).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(ROOT / path, Path(directory) / path)
            stamp_version.stamp(Path(directory), "43")
            shared = tomllib.loads(Path(directory, "Cargo.toml").read_text())["workspace"]["package"]["version"]
            locked = {package["name"]: package["version"]
                      for package in tomllib.loads(Path(directory, "Cargo.lock").read_text())["package"]
                      if "source" not in package}
            for path in manifests:
                package = tomllib.loads(Path(directory, path).read_text())["package"]
                version = package["version"] if isinstance(package["version"], str) else shared
                self.assertRegex(version, r"^\d+\.\d+\.43$", path)
                self.assertEqual(locked[package["name"]], version, path)
            cli = Path(directory) / lumen
            package = tomllib.loads((cli / "Cargo.toml").read_text())["package"]
            self.assertTrue(package["version"].endswith(".43"))
            locked_cli = tomllib.loads((cli / "Cargo.lock").read_text())["package"]
            self.assertIn((package["name"], package["version"]), [(p["name"], p["version"]) for p in locked_cli])
            # Only versions change.
            for path in [Path("Cargo.toml"), Path("Cargo.lock"), *manifests]:
                before, after = ((root / path).read_text().splitlines() for root in (ROOT, Path(directory)))
                self.assertEqual(len(before), len(after), path)
                self.assertTrue(all(new.startswith("version") for old, new in zip(before, after) if old != new), path)

    def test_only_a_plain_version_is_stamped(self):
        self.assertEqual(stamp_version.stamped("1.11.0", "43"), "1.11.43")
        with self.assertRaises(SystemExit):
            stamp_version.stamped("1.11.0-beta.1", "43")


class Workflow(unittest.TestCase):
    RELEASE = (ROOT / ".github/workflows/release.yml").read_text()
    PRODUCT = (ROOT / ".github/workflows/release-product.yml").read_text()
    APPS = (ROOT / ".github/workflows/release-apps.yml").read_text()
    APP = (ROOT / ".github/workflows/release-app.yml").read_text()
    BUNDLED = (ROOT / ".github/workflows/release-bundled-apps.yml").read_text()
    PUBLISH_APPS = (ROOT / ".github/workflows/publish-apps.yml").read_text()

    def job(self, workflow, name):
        return re.split(r"(?m)^  [\w-]+:\n", workflow.split(f"\n  {name}:\n")[1])[0]

    def test_a_change_to_the_release_runs_these_tests(self):
        for path in (".github/workflows/package.yml", ".github/workflows/release.yml",
                     ".github/workflows/release-product.yml", ".github/workflows/release-apps.yml",
                     ".github/workflows/release-app.yml", ".github/workflows/publish-apps.yml",
                     ".github/workflows/release-bundled-apps.yml", "scripts/release/wait-for-moonframe.sh",
                     "scripts/release/gh-api.sh", "scripts/release/release-number.sh", "scripts/release/apps.py",
                     "scripts/release/released-app.sh", "scripts/release/update-homebrew.sh",
                     "scripts/release/stamp-version.py", "scripts/ci/release_plan.py"):
            self.assertTrue(plan([path])["planner"], path)

    def test_a_change_to_signing_and_publishing_builds_no_package(self):
        for name in ("release.yml", "release-apps.yml", "release-app.yml", "release-bundled-apps.yml",
                     "publish-apps.yml", "release-product.yml"):
            jobs = plan([f".github/workflows/{name}"], release=True)
            self.assertEqual((jobs["package"], jobs["products"]), ([], []), name)
        # What makes them does.
        self.assertTrue(plan([".github/workflows/package.yml"])["package"])
        self.assertTrue(plan([".github/workflows/products.yml"])["products"])

    def test_a_run_that_releases_nothing_replaces_no_other(self):
        self.assertIn("github.triggering_actor == 'penso'", self.job(self.RELEASE, "validate"))
        group = re.search(r"(?m)^  group: (.*)$", self.RELEASE)[1]
        self.assertEqual(group, "release${{ github.triggering_actor != 'penso' && format('-{0}', github.run_id) || '' }}")

    def test_a_release_starts_with_one_job_that_guards_it(self):
        # Not one job after another, each waiting for a runner.
        for workflow, first, audits in ((self.RELEASE, "validate", True), (self.APPS, "plan", True),
                                        (self.PRODUCT, "validate", False), (self.APP, "check", False),
                                        (self.BUNDLED, "check", False)):
            starts = [name for name in re.findall(r"(?m)^  ([\w-]+):$", workflow.split("\njobs:\n")[1])
                      if not re.search(r"(?m)^    needs:", self.job(workflow, name))]
            self.assertEqual(starts, [first])
            job = self.job(workflow, first)
            for guard in ("github.ref == 'refs/heads/main'", "github.actor == 'penso'", "github.triggering_actor == 'penso'"):
                self.assertIn(guard, job)
            self.assertEqual("uses: zizmorcore/zizmor-action@" in job, audits)
            self.assertNotRegex(job, r"\n    environment:|\bsecrets\.|: write\b")

    def test_nothing_is_signed_before_ci_has_passed(self):
        for workflow, name, gate in ((self.RELEASE, "sign-macos", "ci-gate"), (self.RELEASE, "sign-windows", "ci-gate"),
                                     (self.RELEASE, "attest", "ci-gate"), (self.APPS, "product", "products-gate")):
            job = self.job(workflow, name)
            self.assertIn(gate, re.search(r"needs: \[(.*)\]", job)[1].split(", "))
            self.assertIn(f"needs.{gate}.outputs.passed == 'true'", job)
        # Moonframe is released on its own checks, a product on all of them.
        job = re.search(r'wait-for-ci\.sh "\$SHA" "(.*)" \|', self.job(self.RELEASE, "ci-gate"))[1]
        self.assertIn(f"\n    name: {job}\n", (ROOT / ".github/workflows/ci.yml").read_text())
        self.assertIn('wait-for-ci.sh "$GITHUB_SHA" |', self.job(self.APPS, "products-gate"))
        # Every other job with the credentials comes after one of those.
        for workflow, name, before in (
                (self.RELEASE, "publish", "attest"),
                (self.PUBLISH_APPS, "publish", "attest")):
            job = self.job(workflow, name)
            self.assertIn(before, re.findall(r"[\w-]+", re.search(r"needs: (.*)", job)[1]))
            self.assertIn(f"needs.{before}.result == 'success'", job)
        # Packages are built meanwhile, by jobs with no credentials.
        for name in ("package", "sbom"):
            job = self.job(self.RELEASE, name)
            self.assertNotIn("ci-gate", job)
            self.assertNotRegex(job, r"environment:|secrets|: write")

    def test_a_commit_that_is_not_released_gives_its_runners_back(self):
        gate = self.job(self.RELEASE, "ci-gate")
        self.assertRegex(gate, r"if: steps\.wait\.outputs\.passed == 'false'\n(.*\n){2} +run: gh run cancel \"\$GITHUB_RUN_ID\"")
        # A product's failure stops no app's release.
        self.assertNotIn("run cancel", self.APPS)
        self.assertIn("actions: write", gate)
        # Failed or timed-out packaging/SBOM jobs cancel push releases right away.
        for watcher, upstream in (("stop-failed-package", "package"), ("stop-failed-sbom", "sbom")):
            with self.subTest(job=watcher):
                job = self.job(self.RELEASE, watcher)
                self.assertIn(f"    needs: {upstream}\n", job)
                self.assertIn("!cancelled() &&", job)
                self.assertIn(f"(needs.{upstream}.result == 'failure' || needs.{upstream}.result == 'cancelled') &&", job)
                self.assertIn("github.event_name == 'push' && github.ref == 'refs/heads/main' &&", job)
                self.assertIn("github.actor == 'penso' && github.triggering_actor == 'penso'", job)
                self.assertIn("actions: write # cancel this run", job)
                self.assertNotIn("actions/checkout", job)
                self.assertNotIn("secrets.", job)
                self.assertIn('gh run cancel "$GITHUB_RUN_ID" --repo "$GITHUB_REPOSITORY"', job)
        pkg_call = self.job(self.RELEASE, "package")
        self.assertIn("fail-fast: ${{ github.event_name == 'push' }}\n", pkg_call)
        self.assertIn("platform: [macos, linux, windows]\n", pkg_call)
        self.assertIn("fail_fast: ${{ github.event_name == 'push' }}\n", pkg_call)
        package = (ROOT / ".github/workflows/package.yml").read_text()
        self.assertIn("format('{0}-{1}', github.run_id, inputs.platforms)", package)
        self.assertIn("fail-fast: ${{ inputs.fail_fast == true }}\n", package)
        self.assertNotIn("fail-fast: false", package)
        self.assertIn("uses: ./.github/actions/windows-build-env # zizmor: ignore[self-repository]", package)
        action = (ROOT / ".github/actions/windows-build-env/action.yml").read_text()
        self.assertIn("Add-MpPreference -ExclusionPath", action)
        self.assertNotIn("DisableRealtimeMonitoring", action)
        self.assertIn("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER", action)
        self.assertEqual(action.count("# keep-sorted start"), 2)
        self.assertEqual(action.count("# keep-sorted end"), 2)
        iss = (ROOT / "scripts/release/installer.iss").read_text()
        for directive in ("LZMAUseSeparateProcess=yes\n", "CompressionThreads=auto\n", "LZMANumBlockThreads=4\n"):
            self.assertIn(directive, iss)

    def test_moonframe_ships_without_waiting_for_the_apps(self):
        self.assertIn("part: moonframe\n", self.job(self.RELEASE, "package"))
        package = (ROOT / ".github/workflows/package.yml").read_text()
        for name in ("macos", "linux", "windows"):
            self.assertIn(f"inputs.part != 'moonframe' && needs.{name}.result == 'success'", self.job(package, f"apps-{name}"))
        self.assertIn("needs: macos-build\n", self.job(package, "macos"))
        # Nor does the next Moonframe: they are no part of its workflow, where
        # one release waits for the one before to end.
        self.assertNotIn("publish-apps.yml #", self.RELEASE.split("\njobs:\n")[1])
        self.assertRegex(self.BUNDLED, r"(?m)^  group: release-bundled-apps\n  cancel-in-progress: false$")

    def test_the_bundled_apps_follow_moonframe(self):
        gate = self.job(self.APPS, "moonframe-gate")
        self.assertIn("if: needs.plan.outputs.bundled == 'true'", gate)
        self.assertIn('wait-for-moonframe.sh "$NUMBER" "$VERSION" |', gate)
        self.assertNotRegex(gate, r"environment:|secrets|: write")
        call = self.job(self.APPS, "bundled")
        self.assertIn("needs.moonframe-gate.outputs.released == 'true'", call)
        # Made of what that release published, with no credential within reach.
        check, package = self.job(self.BUNDLED, "check"), self.job(self.BUNDLED, "package")
        self.assertIn("release_plan.py apps)", check)
        self.assertIn('released-app.sh package-all dist "$TAG"', package)
        for job in (check, package):
            self.assertNotRegex(job, r"environment:|secrets\.|: write")
        # And of that release's commit, the run's own, as what is attested says.
        for job in (check, package):
            self.assertIn("ref: ${{ github.sha }}", job)
        self.assertIn("sha: ${{ github.sha }}", self.job(self.BUNDLED, "publish"))
        self.assertIn('--source-digest "$RELEASE_SHA"', self.job(self.PUBLISH_APPS, "publish"))

    def test_one_app_or_product_waits_for_none_of_moonframes_release(self):
        self.assertNotRegex(self.RELEASE, r"uses: \S+/release-")
        self.assertNotRegex(self.APPS, r"(?m)^concurrency:")
        self.assertNotIn("gate", self.job(self.APPS, "app"))
        for workflow, group in ((self.APP, "release-app-"), (self.PRODUCT, "release-product-")):
            self.assertRegex(workflow, rf"(?m)^  group: {group}\$\{{\{{ inputs\.app \}}\}}\n  cancel-in-progress: false$")
        # What the one before it released is not released again.
        self.assertIn('release_plan.py "$APP"', self.job(self.APP, "check"))
        self.assertIn('release_plan.py "$APP"', self.job(self.PRODUCT, "validate"))
        self.assertIn("if: needs.validate.outputs.due == 'true'", self.job(self.PRODUCT, "package"))
        # They leave some of the five hosted macOS runners to Moonframe's.
        for name in ("app", "product"):
            self.assertRegex(self.job(self.APPS, name), r"max-parallel: [23]\n")

    def test_a_release_by_hand_is_of_the_commit_it_names(self):
        recipe = (ROOT / "justfile").read_text().split("\nrelease:\n")[1].split("\n\n")[0]
        for name, workflow, job in (("release", self.RELEASE, "validate"), ("release-apps", self.APPS, "plan")):
            self.assertIn(f'gh workflow run {name}.yml --ref main -f expected_sha="$sha"', recipe)
            self.assertIn("EXPECTED_SHA: ${{ inputs.expected_sha || github.sha }}", self.job(workflow, job))
            self.assertRegex(self.job(workflow, job), r'"\$EXPECTED_SHA" [!=]= "\$GITHUB_SHA"')

    def test_one_app_ships_only_once_checked_on_the_released_moonframe(self):
        check = self.job(self.APP, "check")
        self.assertIn("github.triggering_actor == 'penso'", check)
        self.assertIn('released-app.sh check "$APP"', check)
        self.assertRegex(check, r'(?s)if \[\[ -n "\$WAITS" \]\]; then.*elif scripts/release/released-app.sh check')
        self.assertIn("if: needs.check.outputs.ready == 'true'", self.job(self.APP, "package"))
        self.assertIn("needs: [check, package]\n", self.job(self.APP, "publish"))
        # Nothing is built or checked with a credential within reach.
        for name in ("check", "package"):
            self.assertNotRegex(self.job(self.APP, name), r"environment:|secrets|: write")

    def test_the_check_installs_every_plugin_the_app_offers(self):
        script = (ROOT / "scripts/release/released-app.sh").read_text()
        check = script.split('if [[ $what == check ]]; then')[1].split("\nfi\n")[0]
        self.assertIn('mod link "$path" --yes', check)
        self.assertIn('done <<<"$parts"', check)

    def test_called_releases_find_the_environments_secrets(self):
        self.assertIn("secrets.MACOS_CERTIFICATE_P12_BASE64", self.PRODUCT)
        self.assertIn("secrets.MACOS_CERTIFICATE_P12_BASE64", self.PUBLISH_APPS)
        for workflow, name in ((self.APPS, "bundled"), (self.BUNDLED, "publish"), (self.APPS, "app"), (self.APPS, "product"), (self.APP, "publish")):
            self.assertRegex(self.job(workflow, name), r"(?m)^    secrets: inherit\b")

    def test_what_ships_never_touches_our_own_machines(self):
        names = ("release", "release-apps", "release-app", "release-bundled-apps", "publish-apps", "release-product",
                 "package")
        for name in names:
            text = (ROOT / f".github/workflows/{name}.yml").read_text()
            self.assertNotRegex(text, r"vars\.CI_|self-hosted|^\s+(macos|linux|linux_arm):.*outputs", name)
        call = self.job(self.PRODUCT, "package")
        self.assertEqual(set(re.findall(r"(?m)^      (\w+): \$", call)), {"matrix", "ref", "number", "signed"})

    def test_only_a_build_that_is_signed_afterwards_may_use_the_keychain(self):
        signed = "signed: ${{ needs.validate.outputs.macos_signed == 'true' }}\n"
        for workflow in (self.RELEASE, self.PRODUCT):
            self.assertIn(signed, self.job(workflow, "package"))
        flag = "MOONFRAME_SIGNED_BUILD: ${{ inputs.signed && '1' || '' }}\n"
        for name, job in (("package", "macos-build"), ("products", "product")):
            self.assertIn(flag, self.job((ROOT / f".github/workflows/{name}.yml").read_text(), job))
        # A pull request's are never signed.
        self.assertNotIn("signed:", (ROOT / ".github/workflows/ci.yml").read_text())
        source = (ROOT / "crates/moonframe-providers/src/signed.rs").read_text()
        self.assertIn('option_env!("MOONFRAME_SIGNED_BUILD")', source)
        # `just signed-app` signs what it builds, so it sets the flag too.
        self.assertIn("\nexport MOONFRAME_SIGNED_BUILD=1\ncargo build ", (ROOT / "scripts/signed-app.sh").read_text())

    def test_the_signing_certificate_is_in_no_environment(self):
        # Without the user's startup files, which may set another PATH.
        for shell, *bare in filter(lambda shell: shutil.which(shell[0]), (("bash", "--norc"), ("zsh", "-f"))):
            with self.subTest(shell), tempfile.TemporaryDirectory() as folder:
                programs = {
                    "pass": 'case $2 in *base64) printf "QUJD\\nREVG\\n" ;; *) echo "it\'s \\$a secret" ;; esac',
                    "just": 'env; echo "args: $*"; echo "stdin:"; cat',
                }
                for name, body in programs.items():
                    program = Path(folder, name)
                    program.write_text(f"#!/bin/sh\n{body}\n")
                    program.chmod(0o755)
                # Exported by a shell that ran the command as it was before.
                env = os.environ | {"PATH": f"{folder}:{os.environ['PATH']}", "MACOS_CERTIFICATE_PASSWORD": "it's $a secret"}
                script = 'eval "$(scripts/signing-env.sh 2>/dev/null)"; signed-app forum'
                said = subprocess.run([shell, *bare, "-c", script], cwd=ROOT, env=env, check=True, capture_output=True, text=True).stdout
                seen, given = said.split("stdin:\n")
                self.assertIn("args: signed-app forum\n", seen)
                self.assertIn("SIGNING_CERTIFICATE=stdin\n", seen)
                self.assertNotIn("QUJD", seen)
                self.assertNotIn("$a secret", seen)
                self.assertEqual(given, "QUJDREVG\nit's $a secret\n")

    def test_every_release_is_a_beta_then_promoted(self):
        for workflow, latest in ((self.RELEASE, "--latest"), (self.PUBLISH_APPS, "--latest=false"), (self.PRODUCT, "--latest=false")):
            job = self.job(workflow, "publish")
            self.assertRegex(job, r"gh release create .*--draft --prerelease")
            # Run again, it starts over from what the failed one left.
            self.assertIn("gh release delete", job)
            # On a tag made before it: GitHub refuses a workflow a release straight
            # on a commit once main's workflow files are no longer the same.
            self.assertRegex(job, r"git/refs\" -X POST(.*\n)+?.*gh release create .*--verify-tag")
            self.assertNotIn("--target", job)
            # In the same job, last: one of its own waits for a runner again.
            published, promotion = job.split("- name: Promote it to production\n")
            self.assertIn("--draft=false", published)
            self.assertNotIn("--prerelease=false", published)
            self.assertNotIn("- name:", promotion)
            # Only Moonframe's own is ever latest.
            self.assertIn(f"--prerelease=false {latest} && break\n", promotion)
            self.assertNotIn("\n  promote:\n", workflow)
        # Homebrew installs production.
        for workflow in (self.RELEASE, self.PUBLISH_APPS):
            self.assertIn("needs.publish.outputs.production == 'true'", self.job(workflow, "homebrew"))
            self.assertIn("production: ${{ steps.promote.outputs.production }}", self.job(workflow, "publish"))

    def test_a_promotion_refused_is_tried_again(self):
        for workflow in (self.RELEASE, self.PUBLISH_APPS, self.PRODUCT):
            for refusals, passes in ((0, True), (2, True), (3, False)):
                with self.subTest(refusals), tempfile.TemporaryDirectory() as directory:
                    result, edits, output = self.promote(workflow, directory, refusals=refusals)
                    self.assertEqual(result.returncode == 0, passes, result.stderr)
                    self.assertEqual(len(edits), min(refusals + 1, 3))
                    if workflow is not self.PRODUCT:
                        self.assertEqual(output, "production=true\n" if passes else "")

    def promote(self, workflow, directory, released="", refusals=0):
        """The step's own commands, with a `gh` that refuses the first edits."""
        script = textwrap.dedent(self.job(workflow, "publish").split("- name: Promote it to production\n")[1].split("        run: |\n")[1])
        root = Path(directory)
        (root / "gh").write_text("""#!/bin/bash
case "$1 $2" in
    "release edit") echo "$@" >>"$DIR/edits"; (($(wc -l <"$DIR/edits") > REFUSALS)) ;;
    *) printf '%s\\n' $RELEASED ;;
esac
""")
        (root / "sleep").write_text("#!/bin/bash\n")
        for name in ("gh", "sleep"):
            (root / name).chmod(0o755)
        for name in ("edits", "output"):
            (root / name).touch()
        result = subprocess.run(["bash", "-ec", script], capture_output=True, text=True, env={
            **os.environ, "PATH": f"{directory}:{os.environ['PATH']}", "DIR": directory, "REFUSALS": str(refusals),
            "RELEASED": released, "TAG": "v1.11.43", "GITHUB_REPOSITORY": "o/r", "GITHUB_OUTPUT": str(root / "output")})
        return result, (root / "edits").read_text().splitlines(), (root / "output").read_text()

    def test_a_product_released_again_keeps_only_its_own_tag(self):
        """The step's own commands, with a `gh` that holds a tag and a release."""
        step = self.job(self.PRODUCT, "publish")
        script = textwrap.dedent(re.search(r"( +repo=\$GITHUB_REPOSITORY\n(?:.*\n)*? +diff -qr dist uploaded\n)", step)[1])
        gh = textwrap.dedent("""\
            #!/usr/bin/env bash
            echo "$*" >> calls
            case "$1 $2" in
              "release view") [[ -f release ]] && cat release ;;
              "release delete") rm release ;;
              "api repos/o/r/git/ref/tags/moonmap-v1.2.3") [[ -f tag ]] && cat tag ;;
              "api repos/o/r/git/refs")
                [[ ! -f tag && "$*" == *"ref=refs/tags/moonmap-v1.2.3"* ]] || exit 1
                for last; do :; done
                echo "${last#sha=}" > tag ;;
              "release create") [[ -f tag && ! -f release && "$*" == *--verify-tag* ]] && echo true > release ;;
              "release download") cp -R dist uploaded ;;
              *) exit 1 ;;
            esac
            """)
        for tag, release, passes, made in (
            (None, None, True, True),
            ("abc", None, True, False),
            ("abc", "true", True, False),
            # Another commit's tag, or a release already out, is left alone.
            ("def", None, False, True),
            ("abc", "false", False, False),
        ):
            with self.subTest(tag=tag, release=release), tempfile.TemporaryDirectory() as root:
                root = Path(root)
                (root / "gh").write_text(gh)
                (root / "gh").chmod(0o755)
                (root / "dist").mkdir()
                (root / "dist/moonmap.zip").write_text("app")
                for name, content in (("tag", tag), ("release", release)):
                    if content:
                        (root / name).write_text(content + "\n")
                run = subprocess.run(["bash", "-euo", "pipefail", "-c", script], cwd=root, capture_output=True, text=True, env=os.environ | {
                    "PATH": f"{root}:{os.environ['PATH']}", "GITHUB_REPOSITORY": "o/r", "RELEASE_SHA": "abc",
                    "APP": "moonmap", "VERSION": "1.2.3"})
                calls = (root / "calls").read_text()
                self.assertEqual(run.returncode == 0, passes, run.stderr)
                self.assertEqual("git/refs -X POST" in calls, made)
                self.assertEqual((root / "tag").read_text().strip(), tag or "abc")
                self.assertEqual("release delete" in calls, release == "true")
                if tag == "def":
                    self.assertNotIn("release create", calls)
                if release == "false":
                    self.assertEqual((root / "release").read_text(), "false\n")

    def test_every_app_is_verified_before_it_is_published(self):
        """The step's own command, with a `gh` that finds one file forged."""
        script = re.search(r"( +root=.*\n(?:.*\n)+? +cut .*\| xargs (?:.*\\\n)+.*)\n", self.job(self.PUBLISH_APPS, "publish"))[1]
        # The trusted keys come once for all, and again when they did not.
        for forged, refusals, passes in (("none", 0, True), ("none", 2, True), ("none", 3, False),
                                         ("App-7.zip", 0, False), ("App-19.zip", 0, False)):
            with tempfile.TemporaryDirectory() as root:
                root = Path(root)
                (root / "gh").write_text("""#!/usr/bin/env bash
if [[ $2 == trusted-root ]]; then
    echo >> roots
    (($(wc -l < roots) <= REFUSALS)) || echo '{"uri": "https://fulcio.sigstore.dev"}'
else
    echo "$3" >> seen
    [[ $3 != "$FORGED" && "$*" == *"--custom-trusted-root $RUNNER_TEMP/trusted-root.jsonl"* ]]
fi
""")
                (root / "sleep").write_text("#!/usr/bin/env bash\n")
                for name in ("gh", "sleep"):
                    (root / name).chmod(0o755)
                files = ["Bob's App-1.zip", *(f"App-{number}.zip" for number in range(20))]
                (root / "SHA256SUMS").write_text("".join(f"{'0' * 64}  {file}\n" for file in files))
                run = subprocess.run(["bash", "-eo", "pipefail", "-c", script], cwd=root, capture_output=True, env=os.environ | {
                    "PATH": f"{root}:{os.environ['PATH']}", "FORGED": forged, "REFUSALS": str(refusals),
                    "RUNNER_TEMP": str(root), "GITHUB_REPOSITORY": "o/r", "RELEASE_SHA": "abc"})
                self.assertEqual(run.returncode == 0, passes, run.stderr)
                self.assertEqual(len((root / "roots").read_text().splitlines()), min(refusals + 1, 3))
                if refusals < 3:
                    self.assertEqual(sorted((root / "seen").read_text().splitlines()), sorted(files))
                else:
                    self.assertFalse((root / "seen").exists())

    def test_the_sites_downloads_follow_every_release(self):
        self.assertIn("needs.publish.outputs.production == 'true'", self.job(self.PUBLISH_APPS, "site"))
        for workflow, name in ((self.PUBLISH_APPS, "site"), (self.APPS, "site-products")):
            self.assertIn("gh workflow run site.yml", self.job(workflow, name))
        site = (ROOT / ".github/workflows/site.yml").read_text()
        self.assertIn("\n  workflow_dispatch:\n", site)
        self.assertLess(site.index("website/tools/downloads.py >>"), site.index("wrangler deploy"))

    def test_an_older_release_never_replaces_a_newer_one(self):
        for released, promoted in (("v1.9.0 v1.11.42 apps-v1.12.0 v2.0.0-beta.1", True), ("", True),
                                   ("v1.11.42 v1.11.100", False), ("v1.12.1", False)):
            with self.subTest(released), tempfile.TemporaryDirectory() as directory:
                result, edits, output = self.promote(self.RELEASE, directory, released)
                # It stays a beta, which is no failure: the apps still go out.
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(len(edits), int(promoted))
                self.assertEqual(output, "production=true\n" if promoted else "")

    def test_every_job_that_reads_the_version_takes_it(self):
        package = (ROOT / ".github/workflows/package.yml").read_text()
        self.assertEqual(package.count('scripts/release/stamp-version.py "$NUMBER"'), package.count("uses: actions/checkout@"))
        for workflow, jobs in ((self.RELEASE, ("validate", "sbom", "sign-macos")), (self.APP, ("check",)),
                               (self.PRODUCT, ("validate", "sign-macos"))):
            for name in jobs:
                self.assertIn("scripts/release/stamp-version.py", self.job(workflow, name), name)


class Casks(unittest.TestCase):
    """Each app's cask, and the tap several releases may write at once."""
    TAP = "git@github.com:moonframehq/homebrew-tap.git"

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.dir = Path(directory.name)
        for name, body in (("curl", """echo '{"ssh_keys": ["key"]}'"""), ("sleep", ":")):
            (self.dir / name).write_text(f"#!/bin/bash\n{body}\n")
            (self.dir / name).chmod(0o755)
        self.env = {**os.environ, "PATH": f"{self.dir}:{os.environ['PATH']}", "HOMEBREW_TAP_SSH_KEY": "key",
                    "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": f"url.{self.dir}/tap.git.insteadOf",
                    "GIT_CONFIG_VALUE_0": self.TAP}
        subprocess.run(["git", "init", "-q", "--bare", "-b", "main", self.dir / "tap.git"], check=True)
        self.git("clone", "-q", self.dir / "tap.git", self.dir / "seed")
        (self.dir / "seed/README.md").write_text("tap")
        self.git("-C", self.dir / "seed", "add", ".")
        self.git("-C", self.dir / "seed", "commit", "-qm", "seed")
        self.git("-C", self.dir / "seed", "push", "-q", "origin", "HEAD:main")

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
                               "-c", "core.hooksPath=/dev/null", *args], check=True, capture_output=True, text=True).stdout

    def update(self, version, *casks, newest=True):
        paths = []
        for name, content in casks:
            path = self.dir / version / f"{name}.rb"
            path.parent.mkdir(exist_ok=True)
            path.write_text(f'  version "{version}"\n{content}\n')
            paths.append(path)
        return subprocess.run([ROOT / "scripts/release/update-homebrew.sh", *(["--newest"] if newest else []), version, *paths],
                              env=self.env, capture_output=True, text=True)

    def tap(self, name):
        return self.git("-C", self.dir / "tap.git", "show", f"main:Casks/{name}.rb")

    def test_lumen_uses_the_verified_archives_in_a_formula(self):
        render = ROOT / "apps/lumen/scripts/release/formula.py"
        sums = self.dir / "SHA256SUMS"
        targets = ("universal-apple-darwin", "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu")
        archives = {f"Lumen-0.1.60-{t}.tar.gz": c * 64 for t, c in zip(targets, "abc")}
        sums.write_text("".join(f"{digest}  {name}\n" for name, digest in archives.items()))
        cmd = [sys.executable, "-B", render, "0.1.60", sums]
        formula = subprocess.check_output(cmd, text=True)
        for name, digest in archives.items():
            self.assertRegex(formula, rf'/download/lumen-v0.1.60/{re.escape(name)}"\s+sha256 "{digest}"')
        path = self.dir / "lumen.rb"
        path.write_text(formula)
        subprocess.run([ROOT / "scripts/release/update-homebrew.sh", "--formula", "0.1.60", path],
                       env=self.env, capture_output=True, check=True)
        self.assertEqual(self.git("-C", self.dir / "tap.git", "show", "main:Formula/lumen.rb"), formula)
        sums.write_text(sums.read_text().replace("a" * 64, "invalid"))
        self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)

    def test_an_app_that_went_out_alone_since_stays(self):
        self.assertEqual(self.update("1.11.60", ("moonframe-simple", "alone")).returncode, 0)
        for version in ("1.11.58", "1.11.60"):
            result = self.update(version, ("moonframe-folio", version), ("moonframe-simple", "with the others"))
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("alone", self.tap("moonframe-simple"))
            self.assertIn(version, self.tap("moonframe-folio"))
            # Moonframe's own is never overtaken, so this would be a mistake.
            self.assertNotEqual(self.update(version, ("moonframe-simple", "other"), newest=False).returncode, 0)
        self.assertEqual(self.update("1.11.100", ("moonframe-simple", "newer")).returncode, 0)
        self.assertIn("newer", self.tap("moonframe-simple"))

    def test_a_push_that_came_second_starts_over(self):
        hook = self.dir / "tap.git/hooks/pre-receive"
        hook.parent.mkdir(exist_ok=True)
        hook.write_text(f"#!/bin/sh\n[ -e {self.dir}/once ] || {{ touch {self.dir}/once; exit 1; }}\n")
        hook.chmod(0o755)
        result = self.update("1.11.60", ("moonframe-simple", "alone"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("attempt 1 of 5", result.stderr)
        self.assertIn("alone", self.tap("moonframe-simple"))

    def test_a_cask_downloads_from_the_release_that_holds_the_app(self):
        names = [app["title"].replace(" ", "-") for app in bundled.apps()]
        sums = self.dir / "SHA256SUMS"
        for only, tag, listed in (((), "apps", names), (("simple",), "simple", ["Simple"])):
            sums.write_text("".join(f"{'a' * 64}  {name}-1.11.60-universal-apple-darwin.dmg\n" for name in listed))
            out = self.dir / f"casks-{tag}"
            subprocess.run([ROOT / "scripts/release/render-app-casks.py", "1.11.60", sums, out, *only],
                           check=True, stdout=subprocess.DEVNULL)
            self.assertEqual(len(list(out.iterdir())), len(listed))
            cask = (out / "moonframe-simple.rb").read_text()
            self.assertIn(f"/download/{tag}-v#{{version}}/Simple-", cask)
            self.assertNotIn("@", cask.replace("@TITLE@", ""))


class ReleaseNumber(unittest.TestCase):
    def test_it_waits_for_the_release_workflows_run(self):
        with tempfile.TemporaryDirectory() as directory:
            gh = Path(directory, "gh")
            gh.write_text("""#!/bin/bash
echo >>"$DIR/asked"
runs='[]'
[[ $(wc -l <"$DIR/asked") -lt 3 ]] || runs='[{"run_number": 70}, {"run_number": 71}]'
jq -r "${!#}" <<<"{\\"workflow_runs\\": $runs}"
""")
            gh.chmod(0o755)
            result = subprocess.run([ROOT / "scripts/release/release-number.sh", "a" * 40], capture_output=True, text=True, env={
                **os.environ, "PATH": f"{directory}:{os.environ['PATH']}", "DIR": directory, "GITHUB_REPOSITORY": "o/r", "PAUSE": "0"})
            self.assertEqual(result.stdout, "71\n", result.stderr)
            self.assertEqual(len(Path(directory, "asked").read_text().splitlines()), 3)


class WaitForCi(unittest.TestCase):
    """wait-for-ci.sh, with GitHub's answers to it one after the other."""

    def wait(self, *answers, job="Moonframe passed", event="push", refused=False):
        """`answers` are the run's status and conclusion, and the job's
        conclusion if it ended, at each look."""
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            for look, (status, conclusion, own) in enumerate(answers):
                (root / f"run{look}").write_text(json.dumps({"workflow_runs": [
                    {"id": 1, "run_number": 1, "status": "completed", "conclusion": "failure"},
                    {"id": 2, "run_number": 2, "status": status, "conclusion": conclusion}]}))
                jobs = [{"name": "Lint", "status": "completed", "conclusion": "failure"}]
                if own:
                    jobs.append({"name": "Moonframe passed", "status": "completed", "conclusion": own})
                (root / f"jobs{look}").write_text(json.dumps({"jobs": jobs}))
            (root / "look").write_text("0")
            (root / "gh").write_text(textwrap.dedent("""\
                #!/usr/bin/env bash
                look=$(<"$ROOT/look")
                case "$*" in
                  *rerun*) echo rerun >> "$ROOT/reruns"; exit "$REFUSED" ;;
                  */runs/2/jobs*) file=jobs$look ;;
                  *ci.yml/runs*) file=run$look ;;
                  *) exit 1 ;;
                esac
                while [[ $1 != --jq ]]; do shift; done
                jq -r "$2" "$ROOT/$file"
                """))
            (root / "sleep").write_text('#!/usr/bin/env bash\necho $(($(<"$ROOT/look") + 1)) > "$ROOT/look"\n')
            for name in ("gh", "sleep"):
                (root / name).chmod(0o755)
            run = subprocess.run(
                ["bash", ROOT / "scripts/release/wait-for-ci.sh", "abc", *([job] if job else [])],
                capture_output=True, text=True, timeout=30,
                env=os.environ | {"ROOT": str(root), "REFUSED": str(int(refused)), "PATH": f"{root}:{os.environ['PATH']}",
                                  "GITHUB_REPOSITORY": "o/r", "GITHUB_EVENT_NAME": event})
            return run.returncode, run.stdout.strip(), int((root / "look").read_text()), (root / "reruns").exists()

    RUNNING = ("in_progress", None, None)

    def test_moonframe_goes_once_its_own_checks_pass(self):
        self.assertEqual(self.wait(self.RUNNING, ("in_progress", None, "success")), (0, "passed=true", 1, False))
        # The products' tests failed since: not Moonframe's to wait for.
        self.assertEqual(self.wait(("completed", "failure", "success")), (0, "passed=true", 0, False))
        self.assertEqual(self.wait(("in_progress", None, "failure")), (0, "passed=false", 0, False))

    def test_a_product_waits_for_everything(self):
        self.assertEqual(self.wait(("in_progress", None, "success"), ("completed", "success", "success"), job=""),
                         (0, "passed=true", 1, False))
        self.assertEqual(self.wait(("completed", "failure", "success"), job=""), (0, "passed=false", 0, False))

    def test_a_replaced_run_ends_the_wait(self):
        self.assertEqual(self.wait(self.RUNNING, ("completed", "cancelled", None)), (0, "passed=false", 1, False))

    def test_by_hand_a_cancelled_run_is_rerun_once(self):
        cancelled, passed = ("completed", "cancelled", None), ("in_progress", None, "success")
        self.assertEqual(self.wait(cancelled, self.RUNNING, passed, event="workflow_dispatch"),
                         (0, "passed=true", 2, True))
        self.assertEqual(self.wait(cancelled, cancelled, event="workflow_dispatch"), (1, "", 1, True))
        self.assertEqual(self.wait(("completed", "failure", None), event="workflow_dispatch"), (1, "", 0, False))
        # Cancelled with the run, the job was skipped: still a run to start again.
        for own in ("skipped", "cancelled"):
            self.assertEqual(self.wait(("completed", "cancelled", own), passed, event="workflow_dispatch"),
                             (0, "passed=true", 1, True))
        # The products' wait was first to re-run it, and GitHub refuses this one.
        self.assertEqual(self.wait(cancelled, self.RUNNING, passed, event="workflow_dispatch", refused=True),
                         (0, "passed=true", 2, True))
        self.assertEqual(self.wait(cancelled, cancelled, event="workflow_dispatch", refused=True), (1, "", 1, True))


class WaitForMoonframe(unittest.TestCase):
    """wait-for-moonframe.sh, for release 97, with GitHub's answers in turn."""

    def wait(self, *answers):
        """`answers` are the run's status and v1.11.97's `draft` and
        `prerelease`, if it is there, at each look."""
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            for look, (status, release) in enumerate(answers):
                (root / f"run{look}").write_text(json.dumps({"workflow_runs": [
                    {"run_number": 98, "status": "pending"}, {"run_number": 97, "status": status},
                    {"run_number": 96, "status": "completed"}]}))
                releases = [{"tag_name": "v1.11.96", "draft": False, "prerelease": False}]
                if release:
                    releases.append({"tag_name": "v1.11.97", "draft": release[0], "prerelease": release[1]})
                (root / f"releases{look}").write_text(json.dumps(releases))
            (root / "look").write_text("0")
            (root / "gh").write_text(textwrap.dedent("""\
                #!/usr/bin/env bash
                look=$(<"$ROOT/look")
                case "$*" in
                  *release.yml/runs*) file=run$look ;;
                  *) file=releases$look ;;
                esac
                while [[ $1 != --jq ]]; do shift; done
                jq -r "$2" "$ROOT/$file"
                """))
            (root / "sleep").write_text('#!/usr/bin/env bash\necho $(($(<"$ROOT/look") + 1)) > "$ROOT/look"\n')
            for name in ("gh", "sleep"):
                (root / name).chmod(0o755)
            run = subprocess.run(
                ["bash", ROOT / "scripts/release/wait-for-moonframe.sh", "97", "1.11.97"],
                capture_output=True, text=True, timeout=30,
                env=os.environ | {"ROOT": str(root), "PATH": f"{root}:{os.environ['PATH']}", "GITHUB_REPOSITORY": "o/r"})
            self.assertEqual(run.returncode, 0, run.stderr)
            return run.stdout.strip(), int((root / "look").read_text())

    def test_it_waits_for_production(self):
        self.assertEqual(self.wait(("pending", None), ("in_progress", None), ("in_progress", (True, True)),
                                   ("in_progress", (False, True)), ("in_progress", (False, False))), ("released=true", 4))
        self.assertEqual(self.wait(("completed", (False, False))), ("released=true", 0))

    def test_a_release_that_failed_or_gave_way_ends_the_wait(self):
        self.assertEqual(self.wait(("in_progress", None), ("completed", None)), ("released=false", 1))
        self.assertEqual(self.wait(("completed", (False, True))), ("released=false", 0))


class SignApps(unittest.TestCase):
    """sign-apps.sh itself, with every macOS tool, and the repository's
    scripts it calls, a stand-in."""
    SCRIPTS = {"version.sh": "echo 1.2.3", "make-dmg.sh": '[[ $1 != */"$UNMADE".app ]] && touch "$2"'}
    TOOLS = {
        "uname": "echo Darwin",
        "base64": "cat",
        "codesign": "",
        "ditto": '[[ $1 == -c ]] && touch "${@: -1}"; exit 0',
        "plutil": "scripts/release/version.sh",
        "security": "",
        "sleep": "",
        "spctl": "",
        # A disk image is accepted only once all three are submitted.
        "xcrun": """
            [[ $1 == notarytool ]] || { echo "$1 $2 ${@: -1}" >> "$LOG/calls"; exit 0; }
            name=$(basename "$3")
            if [[ $name == *.dmg ]]; then
                touch "$LOG/$name"
                for _ in {1..100}; do
                    images=("$LOG"/*.dmg)
                    [[ ${#images[@]} == 3 ]] && break
                    /bin/sleep 0.1
                done
                [[ ${#images[@]} == 3 ]] || { echo '{"status": "Alone"}'; echo "$name alone" >> "$LOG/calls"; exit 0; }
            fi
            if [[ $name == "$REJECTED" ]]; then echo '{"status": "Invalid"}'; else echo '{"status": "Accepted"}'; fi
        """,
    }

    def sign(self, rejected="", unmade=""):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            for name in ("tools", "log", "bundle", "tmp", "scripts/release"):
                (root / name).mkdir(parents=True)
            shutil.copy(ROOT / "scripts/release/sign-apps.sh", root / "scripts/release")
            for folder, scripts in (("tools", self.TOOLS), ("scripts/release", self.SCRIPTS)):
                for name, script in scripts.items():
                    (root / folder / name).write_text("#!/usr/bin/env bash\n" + textwrap.dedent(script) + "\n")
                    (root / folder / name).chmod(0o755)
            for name in ("Folio", "Lemon Grove", "Simple"):
                (root / "bundle" / f"{name}.app/Contents/MacOS").mkdir(parents=True)
            subprocess.run(["tar", "-cf", root / "apps.tar", "-C", root / "bundle", "."], check=True)
            secrets = dict.fromkeys(("MACOS_CERTIFICATE_P12_BASE64", "MACOS_CERTIFICATE_PASSWORD",
                                     "APPLE_API_PRIVATE_KEY", "APPLE_API_KEY_ID", "APPLE_API_ISSUER_ID"), "x")
            run = subprocess.run(
                ["bash", "scripts/release/sign-apps.sh", root / "apps.tar", root / "out"], cwd=root,
                capture_output=True, text=True, timeout=60, env=os.environ | secrets | {
                    "MACOS_SIGNING_IDENTITY": "Developer ID Application: Test", "REJECTED": rejected,
                    "UNMADE": unmade,
                    "LOG": str(root / "log"), "TMPDIR": str(root / "tmp"),
                    "PATH": f"{root / 'tools'}:{os.environ['PATH']}"})
            calls = (root / "log/calls").read_text() if (root / "log/calls").exists() else ""
            return run, sorted(path.name for path in (root / "out").iterdir()), calls

    def test_the_disk_images_are_notarized_together(self):
        run, made, calls = self.sign()
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(made, [f"{name}-1.2.3-universal-apple-darwin.dmg"
                                for name in ("Folio", "Lemon-Grove", "Simple")])
        self.assertEqual(calls.count(".dmg"), 3)

    def test_one_that_is_refused_fails_them_all(self):
        # The last one's answer is not the only one that counts.
        for rejected in ("Folio.dmg", "Simple.dmg", "apps.zip"):
            run, made, _ = self.sign(rejected)
            self.assertNotEqual(run.returncode, 0, rejected)
            self.assertEqual(made, [], rejected)
            self.assertIn(f"{rejected}: notarization was not accepted", run.stderr)

    def test_one_that_cannot_be_made_stops_the_others(self):
        run, made, calls = self.sign(unmade="Simple")
        self.assertNotEqual(run.returncode, 0)
        self.assertEqual(made, [])
        # Left running, each would have given up on the third by itself.
        self.assertNotIn("alone", calls)


if __name__ == "__main__":
    unittest.main()
