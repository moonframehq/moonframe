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
                     "scripts/release/split-symbols.sh", "scripts/release/stamp-version.py",
                     "scripts/release/symbolicate.py", "scripts/ci/release_plan.py"):
            self.assertTrue(plan([path])["planner"], path)

    def test_a_run_that_releases_nothing_replaces_no_other(self):
        self.assertIn("github.triggering_actor == 'penso'", self.job(self.RELEASE, "audit"))
        group = re.search(r"(?m)^  group: (.*)$", self.RELEASE)[1]
        self.assertEqual(group, "release${{ github.triggering_actor != 'penso' && format('-{0}', github.run_id) || '' }}")

    def test_nothing_is_signed_before_ci_has_passed(self):
        for name, gate in (("sign-macos", "ci-gate"), ("sign-windows", "ci-gate"), ("attest", "ci-gate"),
                           ("products", "products-gate")):
            job = self.job(self.RELEASE, name)
            self.assertIn(gate, re.search(r"needs: \[(.*)\]", job)[1].split(", "))
            self.assertIn(f"needs.{gate}.outputs.passed == 'true'", job)
        # Moonframe is released on its own checks, a product on all of them.
        job = re.search(r'wait-for-ci\.sh "\$SHA" "(.*)" \|', self.job(self.RELEASE, "ci-gate"))[1]
        self.assertIn(f"\n    name: {job}\n", (ROOT / ".github/workflows/ci.yml").read_text())
        self.assertIn('wait-for-ci.sh "$SHA" |', self.job(self.RELEASE, "products-gate"))
        # Every other job with the credentials comes after one of those.
        for name, before in (("publish", "attest"), ("promote", "publish"), ("sign-apps", "publish"),
                             ("sign-apps-windows", "publish"), ("attest-apps", "publish"),
                             ("publish-apps", "attest-apps"), ("promote-apps", "publish-apps")):
            job = self.job(self.RELEASE, name)
            self.assertIn(before, re.findall(r"[\w-]+", re.search(r"needs: (.*)", job)[1]))
            self.assertIn(f"needs.{before}.result == 'success'", job)
        # Packages are built meanwhile, by jobs with no credentials.
        for name in ("package", "package-apps", "sbom"):
            job = self.job(self.RELEASE, name)
            self.assertNotIn("ci-gate", job)
            self.assertNotRegex(job, r"environment:|secrets|: write")

    def test_a_commit_that_is_not_released_gives_its_runners_back(self):
        gate = self.job(self.RELEASE, "ci-gate")
        self.assertRegex(gate, r"if: steps\.wait\.outputs\.passed == 'false'\n(.*\n){2} +run: gh run cancel \"\$GITHUB_RUN_ID\"")
        # A product's failure stops none of Moonframe's release.
        self.assertNotIn("run cancel", self.job(self.RELEASE, "products-gate"))
        self.assertIn("actions: write", gate)

    def test_moonframe_ships_without_waiting_for_the_apps(self):
        self.assertIn("part: moonframe\n", self.job(self.RELEASE, "package"))
        self.assertIn("part: apps\n", self.job(self.RELEASE, "package-apps"))
        for name in ("sign-macos", "sign-windows", "attest", "publish", "promote"):
            self.assertNotIn("package-apps", self.job(self.RELEASE, name))
        for name in ("sign-apps", "sign-apps-windows", "attest-apps"):
            self.assertIn("needs.package-apps.result == 'success'", self.job(self.RELEASE, name))
        package = (ROOT / ".github/workflows/package.yml").read_text()
        for name in ("macos-build", "linux", "windows"):
            self.assertIn("if: inputs.part != 'apps' && (", self.job(package, name))
            app = self.job(package, f"apps-{name.removesuffix('-build')}")
            self.assertIn("(inputs.part == 'apps' || inputs.part != 'moonframe' && needs.", app)
        self.assertIn("needs: macos-build\n", self.job(package, "macos"))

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


@unittest.skipUnless(sys.platform in ("darwin", "linux") and shutil.which("rustc"), "needs rustc")
class Symbols(unittest.TestCase):
    """A stripped build's crash report, read with the symbols split off it."""
    APP = """
        pub mod crash {{ pub mod trace {{ include!("{trace}"); }} }}
        #[inline(never)]
        fn fails() -> String {{ std::hint::black_box(crash::trace::trace()) }}
        fn main() {{ println!("{{}}", fails()); }}
    """

    def test_a_stripped_builds_report_can_be_read(self):
        trace = (ROOT / "crates/moonframe/src/crash/trace.rs").read_text()
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            # An included file cannot start with module docs.
            (folder / "trace.rs").write_text(re.sub(r"(?m)^//!.*\n", "", trace))
            (folder / "app.rs").write_text(textwrap.dedent(self.APP.format(trace=folder / "trace.rs")))
            subprocess.run(["rustc", "--edition=2024", "-O", "--crate-name=moonframe", "app.rs", "-o", "app"],
                           cwd=folder, check=True)
            target = "test-apple-darwin" if sys.platform == "darwin" else "test-unknown-linux-gnu"
            # Twice, as packaging again without a change does.
            for _ in range(2):
                split = subprocess.run(["bash", ROOT / "scripts/release/split-symbols.sh", "app", target, "symbols"],
                                       cwd=folder, check=True, capture_output=True, text=True)
            report = subprocess.check_output([folder / "stripped/app"], text=True)
            self.assertNotIn("fails", report)
            (folder / "report.txt").write_text(report)
            read = subprocess.check_output([sys.executable, "-B", ROOT / "scripts/release/symbolicate.py",
                                            "report.txt", split.stdout.strip()], cwd=folder, text=True)
        self.assertRegex(read, r"- moonframe(\[\w+\])?::fails")
        self.assertRegex(read, r"- moonframe(\[\w+\])?::main")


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
