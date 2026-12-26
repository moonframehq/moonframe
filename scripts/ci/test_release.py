"""What a merge to main releases, at which version, and in what order."""
from importlib.util import module_from_spec, spec_from_file_location
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import textwrap
import tomllib
import unittest
from unittest import mock

from plan import PRODUCTS, ROOT, plan
from release_plan import in_production, last_release, releases

spec = spec_from_file_location("stamp_version", ROOT / "scripts/release/stamp-version.py")
stamp_version = module_from_spec(spec)
spec.loader.exec_module(stamp_version)


class ReleasePlan(unittest.TestCase):
    tags = ["v1.9.0", "v1.11.7", "v1.11.43", "v2.0.0-beta.1", "apps-v1.11.43", "vnext",
            *(f"{app}-v0.1.{number}" for app in PRODUCTS for number in (9, 10))]

    def plan(self, *files, tags=None):
        asked = []
        result = releases(self.tags if tags is None else tags, lambda tag: asked.append(tag) or list(files))
        return result, asked

    def test_the_last_release_is_by_number(self):
        self.assertEqual(last_release("v", self.tags), "v1.11.43")
        self.assertEqual(last_release("moonmap-v", self.tags), "moonmap-v0.1.10")
        self.assertIsNone(last_release("other-v", self.tags))

    def test_each_is_compared_with_its_own_last_release(self):
        _, asked = self.plan()
        self.assertEqual(sorted(asked), sorted(["v1.11.43", "apps-v1.11.43", *(f"{app}-v0.1.10" for app in PRODUCTS)]))

    def test_a_change_releases_what_it_reaches(self):
        for files, framework, products in (
            (["apps/simple/main.luau"], True, []),
            (["crates/moonframe/src/lib.rs"], True, []),
            (["scripts/release/make-dmg.sh"], True, []),
            (["apps/moonmap/crates/moonmap-app/src/main.rs"], False, ["moonmap"]),
            (["apps/moonmux/app/main.luau", "apps/simple/main.luau"], True, ["moonmux"]),
            (["docs/library.md", "website/site/index.html", "apps/moonmap/README.md"], False, []),
            ([], False, []),
        ):
            with self.subTest(files):
                self.assertEqual(self.plan(*files)[0], (framework, products))

    def test_bundled_apps_that_failed_are_released_again(self):
        tags = ["apps-v1.11.42" if tag.startswith("apps-v") else tag for tag in self.tags]
        changed = {"apps-v1.11.42": ["apps/simple/main.luau"]}
        self.assertEqual(releases(tags, lambda tag: changed.get(tag, [])), (True, []))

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
        self.assertEqual(self.plan(tags=[])[0], (True, sorted(PRODUCTS)))
        # A diff git could not make: release rather than miss a change.
        self.assertEqual(releases(self.tags, lambda tag: None), (True, sorted(PRODUCTS)))


class Version(unittest.TestCase):
    def test_every_manifest_and_the_lock_move_together(self):
        members = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["members"]
        manifests = [path.relative_to(ROOT) for member in members for path in ROOT.glob(f"{member}/Cargo.toml")]
        with tempfile.TemporaryDirectory() as directory:
            for path in [Path("Cargo.toml"), Path("Cargo.lock"), *manifests]:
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

    def job(self, workflow, name):
        return re.split(r"(?m)^  [\w-]+:\n", workflow.split(f"\n  {name}:\n")[1])[0]

    def test_a_change_to_the_release_runs_these_tests(self):
        for path in (".github/workflows/package.yml", ".github/workflows/release.yml",
                     ".github/workflows/release-product.yml", "scripts/release/gh-api.sh",
                     "scripts/release/stamp-version.py", "scripts/ci/release_plan.py"):
            self.assertTrue(plan([path])["planner"], path)

    def test_a_run_that_releases_nothing_replaces_no_other(self):
        self.assertIn("github.triggering_actor == 'penso'", self.job(self.RELEASE, "audit"))
        group = re.search(r"(?m)^  group: (.*)$", self.RELEASE)[1]
        self.assertEqual(group, "release${{ github.triggering_actor != 'penso' && format('-{0}', github.run_id) || '' }}")

    def test_nothing_is_built_before_ci_has_passed(self):
        for name in ("package", "sbom", "products"):
            job = self.job(self.RELEASE, name)
            self.assertIn("ci-gate", re.search(r"needs: \[(.*)\]", job)[1])
            self.assertIn("needs.ci-gate.outputs.passed == 'true'", job)

    def test_products_leave_the_macos_runners_to_signing(self):
        job = self.job(self.RELEASE, "products")
        needs = re.search(r"needs: \[(.*)\]", job)[1].split(", ")
        self.assertLessEqual({"package", "sign-macos", "sign-apps"}, set(needs))
        # Signing that failed, or is not set up, holds back no product.
        self.assertIn("!cancelled()", job)
        self.assertNotIn("needs.sign", job)

    def test_products_are_signed_with_the_release_environments_secrets(self):
        self.assertIn("secrets.MACOS_CERTIFICATE_P12_BASE64", self.PRODUCT)
        self.assertRegex(self.job(self.RELEASE, "products"), r"(?m)^    secrets: inherit\b")

    def test_what_ships_never_touches_our_own_machines(self):
        names = ("release", "release-product", "package")
        for name in names:
            text = (ROOT / f".github/workflows/{name}.yml").read_text()
            self.assertNotRegex(text, r"vars\.CI_|self-hosted|^\s+(macos|linux|linux_arm):.*outputs", name)
        call = self.job(self.PRODUCT, "package")
        self.assertEqual(set(re.findall(r"(?m)^      (\w+): \$", call)), {"matrix", "ref", "number"})

    def test_every_release_is_a_beta_then_promoted(self):
        for workflow, publish, promote in ((self.RELEASE, "publish", "promote"),
                                           (self.RELEASE, "publish-apps", "promote-apps"),
                                           (self.PRODUCT, "publish", "promote")):
            self.assertRegex(self.job(workflow, publish), r"gh release create .*--draft --prerelease")
            # Run again, it starts over from what the failed one left.
            self.assertIn("gh release delete", self.job(workflow, publish))
            job = self.job(workflow, promote)
            self.assertIn(f"needs.{publish}.result == 'success'", job)
            self.assertIn("--prerelease=false", job)
        # Homebrew installs production; only Moonframe's own is ever latest.
        for brew, promote in (("homebrew", "promote"), ("homebrew-apps", "promote-apps")):
            self.assertIn(f"needs.{promote}.result == 'success'", self.job(self.RELEASE, brew))
        self.assertRegex(self.job(self.RELEASE, "promote"), r"--latest\n")
        self.assertIn("--latest=false", self.job(self.RELEASE, "promote-apps"))
        self.assertIn("--latest=false", self.job(self.PRODUCT, "promote"))

    def test_the_sites_downloads_follow_every_release(self):
        self.assertIn("needs.promote-apps.result == 'success'", self.job(self.RELEASE, "site"))
        for name in ("site", "site-products"):
            self.assertIn("gh workflow run site.yml", self.job(self.RELEASE, name))
        script = (ROOT / "website/tools/downloads.py").read_text()
        for app in PRODUCTS:
            self.assertIn(f'    "{app}": "', script)
        site = (ROOT / ".github/workflows/site.yml").read_text()
        self.assertIn("\n  workflow_dispatch:\n", site)
        self.assertLess(site.index("website/tools/downloads.py >>"), site.index("netlify deploy"))

    def test_an_older_release_never_replaces_a_newer_one(self):
        script = textwrap.dedent(self.job(self.RELEASE, "promote").split("        run: |\n")[1])
        for released, promoted in (("v1.9.0 v1.11.42 apps-v1.12.0 v2.0.0-beta.1", True), ("", True),
                                   ("v1.11.42 v1.11.100", False), ("v1.12.1", False)):
            with self.subTest(released), tempfile.TemporaryDirectory() as directory:
                gh = Path(directory, "gh")
                gh.write_text("""#!/bin/bash
case "$1 $2" in
    "release view") echo '{"isDraft": false, "isPrerelease": true}' ;;
    "release edit") echo "$@" >"$DIR/edit" ;;
    *) printf '%s\\n' $RELEASED ;;
esac
""")
                gh.chmod(0o755)
                result = subprocess.run(["bash", "-ec", script], capture_output=True, text=True, env={
                    **os.environ, "PATH": f"{directory}:{os.environ['PATH']}", "DIR": directory,
                    "RELEASED": released, "TAG": "v1.11.43", "GITHUB_REPOSITORY": "o/r"})
                self.assertEqual(result.returncode == 0, promoted, result.stderr)
                self.assertEqual(Path(directory, "edit").exists(), promoted)

    def test_every_job_that_reads_the_version_takes_it(self):
        package = (ROOT / ".github/workflows/package.yml").read_text()
        self.assertEqual(package.count('scripts/release/stamp-version.py "$NUMBER"'), package.count("uses: actions/checkout@"))
        for workflow, jobs in ((self.RELEASE, ("validate", "sbom", "sign-macos", "sign-apps")),
                               (self.PRODUCT, ("validate", "sign-macos"))):
            for name in jobs:
                self.assertIn("scripts/release/stamp-version.py", self.job(workflow, name), name)


if __name__ == "__main__":
    unittest.main()
