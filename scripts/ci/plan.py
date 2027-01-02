"""Compute CI jobs locally or from the immutable GitHub event revisions."""
import argparse
from fnmatch import fnmatchcase
from functools import cache
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib
from typing import NamedTuple

from workspace import builds

ROOT = Path(__file__).resolve().parents[2]
MAC = "macos-15"
LINUX = "ubuntu-24.04"
DESKTOP = (MAC, LINUX, "ubuntu-24.04-arm", "windows-2025")


class Product(NamedTuple):
    main: str  # the crate with the app's executable
    runners: tuple[str, ...]
    released: bool = True  # False: checked, but never packaged or published
    package_runners: tuple[str, ...] = DESKTOP


# The same registry drives local commands, CI and release packaging.
PRODUCTS = {
    # keep-sorted start
    "moonbase": Product("moonbase-app", DESKTOP),
    "mooncast": Product("mooncast", DESKTOP, released=False),
    "moonmail": Product("moonmail-app", DESKTOP),
    "moonmap": Product("moonmap-app", DESKTOP),
    "moonmux": Product("moonmux", DESKTOP),
    "msgvault": Product("msgvault-moonframe", DESKTOP),
    # keep-sorted end
}
# Independent Cargo workspaces use the product test matrix, but have no
# desktop smoke test or framework dependencies.
STANDALONE = {
    # keep-sorted start
    "lumen": Product("lumen-tui-preview", (MAC, LINUX), package_runners=(MAC, LINUX, "ubuntu-24.04-arm")),
    # keep-sorted end
}
TEST_PRODUCTS = PRODUCTS | STANDALONE
RELEASED = {app for app, product in TEST_PRODUCTS.items() if product.released}
TYPED = {"moonbase", "mooncast", "moonmux"}
# Framework crates whose behaviour their products' own tests pin, so a change
# to one runs those products' full checks rather than a smoke launch
# (Moonmail's reader and fidelity tests cover the HTML engine and its view).
PRODUCT_TESTED = {"moonframe-html", "moonframe-html-view"}
FLAGS = {"t3", "types", "workflows", "build", "features", "rune", "lint", "providers", "site", "guide",
         "kotlin", "aar", "swift", "planner", "ui", "mail", "moondata", "catalogue", "repository", "pi"}
PACKAGE = {"macos", "linux", "windows"}
# The label that has a pull request package on macOS too, and a bot's one
# checked there at all.
MACOS_LABEL = "package-macos"

# File globs whose changes never affect compiled code or app bundles.
DOC_GLOBS = (
    # keep-sorted start
    "AGENTS.md",
    "CLAUDE.md",
    "design/*.css",
    "design/*.gif",
    "design/*.html",
    "design/*.jpeg",
    "design/*.jpg",
    "design/*.js",
    "design/*.json",
    "design/*.luau",
    "design/*.md",
    "design/*.png",
    "design/*.py",
    "design/*.sh",
    "design/*.svg",
    "design/*.txt",
    "design/*.webp",
    "docs/*.gif",
    "docs/*.html",
    "docs/*.jpeg",
    "docs/*.jpg",
    "docs/*.md",
    "docs/*.mp4",
    "docs/*.png",
    "docs/*.svg",
    "docs/*.webp",
    "LICENSE",
    "plans/*.css",
    "plans/*.gif",
    "plans/*.html",
    "plans/*.jpeg",
    "plans/*.jpg",
    "plans/*.md",
    "plans/*.png",
    "plans/*.svg",
    "plans/*.webp",
    "plans/.gitattributes",
    "README.md",
    # keep-sorted end
)

# Fixtures compiled or read by framework tests (crates/moonframe*).
RUST_FIXTURE_GLOBS = (
    # keep-sorted start
    "design/cabinet/atlas/collection.js",
    "docs/screenshots/document/light.png",
    "scripts/atlasbench/trace.json",
    "scripts/explorer/authoring/*",
    "scripts/explorer/mounted-review/*",
    "scripts/explorer/raw/*",
    # keep-sorted end
)

# Standalone subprojects, benchmarks, and developer tooling outside the Rust
# workspace and app bundles; source files still run repository policy checks.
TOOLING_GLOBS = (
    # keep-sorted start
    ".gitignore",
    "meridian/river/*",
    "mise.toml",
    "scripts/atlasbench/*",
    "scripts/bench-mcp.py",
    "scripts/bench-prompt-to-app.py",
    "scripts/bench-simple-idle.py",
    "scripts/bundle_sealed.py",
    "scripts/check-invariants.py",
    "scripts/check-tla.sh",
    "scripts/component-shot.sh",
    "scripts/draw-icon.swift",
    "scripts/explorer-bench.py",
    "scripts/explorer/*",
    "scripts/finderbench/*",
    "scripts/forumbench.py",
    "scripts/idlebench.py",
    "scripts/install-app.sh",
    "scripts/layoutbench.py",
    "scripts/matinee-bench.py",
    "scripts/media-ffmpeg.sh",
    "scripts/moonwave-audio/*",
    "scripts/pack-themes.py",
    "scripts/pattern-shots.py",
    "scripts/patterns-data.py",
    "scripts/perf/*",
    "scripts/render-hero.sh",
    "scripts/screencast/*",
    "scripts/screenshot.sh",
    "scripts/sealed_luau.py",
    "scripts/sealed_plan.py",
    "scripts/signed-app.sh",
    "scripts/signing-env.sh",
    "scripts/startbench.py",
    "scripts/tabbench.py",
    "scripts/test_check_invariants.py",
    "scripts/test_sealed_bundle.py",
    "scripts/thumbbench/*",
    "scripts/update-usage-messages.py",
    "scripts/viewbench.py",
    "scripts/window-shot.*",
    "specs/tla/*",
    # keep-sorted end
)


def matches(path, *globs):
    return any(fnmatchcase(path, pattern) for pattern in globs)


def luau_app(top, name):
    """Whether `top`/`name` is a Luau app on Moonframe's own binary
    (scripts/profiles.py), in apps/ or examples/."""
    manifest = ROOT / top / name / "moonframe.toml"
    return (top in {"apps", "examples"} and re.fullmatch("[a-z0-9_-]+", name) is not None
            and manifest.is_file() and "[app]" in manifest.read_text())


def released(top, name):
    """Whether `top`/`name` is a Luau app Moonframe's releases ship as a
    bundle of its own: its moonframe.toml has a [release] table."""
    manifest = ROOT / top / name / "moonframe.toml"
    return luau_app(top, name) and "\n[release]" in "\n" + manifest.read_text()


@cache
def tested_plugin(name):
    """Whether examples/plugins/`name` is checked by the tests in its folder
    alone (`moonframe mod test`), so a change to it builds no Rust but the app
    that runs them. Not one the crates read or test too."""
    if re.fullmatch("[a-z0-9_-]+", name) is None or not (ROOT / "examples/plugins" / name / "tests").is_dir():
        return False
    read = rf'examples/plugins/{name}["/]|(simple|starter)\("{name}"\)'
    # 1 is git's word for none found; anything else, and it is not known.
    return subprocess.run(["git", "grep", "-qE", read, "--", "crates/*.rs"], cwd=ROOT,
                          stderr=subprocess.DEVNULL).returncode == 1


@cache
def consumers():
    graph = {}
    for app in PRODUCTS:
        for package in builds(app):
            graph.setdefault(package, set()).add(app)
    return graph


@cache
def dependencies(root):
    packages = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    edges = {p["name"]: [d.split()[0] for d in p.get("dependencies", [])]
             for p in packages if "source" not in p}
    seen, pending = set(), [root]
    while pending:
        node = pending.pop()
        if node in edges and node not in seen:
            seen.add(node)
            pending.extend(edges[node])
    return seen


def plan(files=None, *, nightly=False, release=False):
    """What to check for `files` (everything when None). With `release`,
    `package` also holds every platform whenever something in a released
    app's bundle may have changed (`bundles`), as release_plan.py asks: pull
    requests package only for packaging changes, as four release builds are
    a lot to wait for."""
    flags, packages, examples, audits = set(), set(), set(), set()
    bundles, plugins = set(), set()
    apps, packaging, provider_dirs = {}, set(), set()

    def package(names, platforms=PACKAGE):
        for app in RELEASED.intersection(names):
            for runner in TEST_PRODUCTS[app].package_runners:
                family = "macos" if runner == MAC else "windows" if runner.startswith("windows") else "linux"
                if family in platforms:
                    packaging.add((app, runner))

    def select(names, mode="test"):
        for app in names:
            if app not in apps or mode == "test":
                apps[app] = mode

    def full():
        flags.update(FLAGS)
        select(TEST_PRODUCTS)
        package(RELEASED)
        examples.add("*")
        packages.update(PACKAGE)
        audits.update(["framework", "providers", "standalone"])

    if files is None:
        full()
    for path in files or []:
        top, _, rest = path.partition("/")
        name, _, sub = rest.partition("/")
        base = path.rsplit("/", 1)[-1]
        if base in {"Cargo.lock", "Cargo.toml", "deny.toml"}:
            if top == "apps" and name in STANDALONE:
                audits.add("standalone")
            else:
                audits.add("providers" if "/providers/" in path else "framework")
        if path.endswith((".rs", ".toml", ".luau", ".sh", ".swift", ".py")):
            flags.add("repository")
        if top == ".github":
            flags.add("workflows")
            if name == "workflows":
                if sub in {"package.yml", "publish-apps.yml", "release.yml", "release-app.yml", "release-apps.yml",
                           "release-bundled-apps.yml", "release-product.yml"}:
                    # scripts/ci/test_release.py reads them. Packages would say
                    # nothing of what comes after them, signing and publishing,
                    # which no pull request can run.
                    flags.add("planner")
                if sub == "ci.yml":
                    flags.update(FLAGS)
                    select(PRODUCTS, "ui")
                    examples.add("*")
                elif sub == "products.yml":
                    flags.add("planner")
                    select(TEST_PRODUCTS)
                    package(RELEASED)
                elif sub == "package.yml":
                    packages.update(PACKAGE)
                elif sub == "supply-chain.yml":
                    audits.update(["framework", "providers", "standalone"])
                elif sub == "site.yml":
                    flags.add("site")
        elif path == ".claude/skills/moonframe-components/SKILL.md":
            flags.update(["ui", "catalogue"])
        elif top == ".claude" and base.endswith(".md"):
            continue
        elif top == "website":
            flags.add("site")
            if path in {"website/tools/apps.py", "website/tools/cloudflare.py", "website/tools/downloads.py"}:
                flags.add("planner")  # scripts/ci/test_downloads.py runs them.
            if "wasm-guide" in path or "wasm-providers" in path:
                flags.add("guide")
        elif path == "docs/wasm-providers.md":
            flags.add("guide")
        elif matches(path, *RUST_FIXTURE_GLOBS):
            flags.update(["build", "lint"])
        elif matches(path, *DOC_GLOBS):
            continue
        elif top == "apps" and name in TEST_PRODUCTS:
            if sub.startswith(("docs/", "design/")) or sub in {"README.md", "AGENTS.md", "CLAUDE.md", "LICENSE", "NOTICE"}:
                continue
            if name in STANDALONE:
                if sub.startswith("scripts/release/"):
                    package([name])
                select([name])
                continue
            if sub.startswith(("scripts/release/", "assets/macos/", "assets/linux/", "assets/windows/")):
                if "macos" in sub or "dmg" in base:
                    package([name], {"macos"})
                elif sub.startswith("assets/linux/"):
                    package([name], {"linux"})
                elif sub.startswith("assets/windows/"):
                    package([name], {"windows"})
                elif base == "package-archive.sh":
                    package([name], {"linux", "windows"})
                else:
                    package([name])
            else:
                select([name], "ui" if path.endswith(".luau") else "test")
            if name == "moonmail" and sub.startswith(("docker/", "scripts/test", "crates/moonmail-network/",
                                                     "crates/moonmail-crypto/", "crates/moonmail-test-maild/")):
                flags.add("mail")
        elif top == "runtimes" and name == "moondata":
            if sub.endswith(".md"):
                continue
            flags.update(["lint", "moondata", "ui"])
            examples.add("studio")
        elif top == "runtimes" and name == "moonkotlin":
            if sub.endswith(".md") or sub == ".gitignore":
                continue
            flags.add("kotlin")
            if not sub.startswith(("src/test/", "design/components/fixtures/")):
                flags.add("aar")
        elif path == "Package.swift" or (top == "runtimes" and name == "moonswift"):
            if not path.endswith(".md"):
                flags.add("swift")
            if sub.startswith(("Packages/MoonKit/Sources/CLuau/luau/",
                               "Packages/MoonKit/Sources/CLuau/include/lua")) or sub == "scripts/vendor-luau.sh":
                flags.update(["kotlin", "aar"])
        elif top == "conformance":
            flags.update(["swift", "build"])
        elif path.startswith(("scripts/ci/test_", "scripts/ci/release_plan.py", "scripts/ci/replay.py",
                              "scripts/ci/wait-for-turn.sh",
                              "scripts/test_ci_runners.py",
                              "scripts/ci-clean-self-hosted.sh", "scripts/ci-runner-job-started.sh",
                              "scripts/ci-runner-job-completed.sh", "scripts/ci-sccache-wrap.sh",
                              "scripts/test_ci_sccache_wrap.py")):
            flags.add("planner")
        elif path.startswith("scripts/ci/"):
            full()
        elif path == "scripts/check-features.py":
            flags.update(["build", "features"])
        elif path == "scripts/check-rune.sh":
            flags.add("rune")
        elif path in {"scripts/test_t3_provider.py", "app/providers/t3/t3.py"}:
            flags.update(["lint", "t3"])
        elif path in {"scripts/test_footprint_provider.py", "scripts/test_machines_provider.py"}:
            # The plugins' process providers' tests run with the types step.
            flags.update(["lint", "types"])
        elif path.startswith(("scripts/setup-luau-lsp", "scripts/luau-types")):
            flags.update(["lint", "types"])
            select(TYPED, "ui")
        elif path.startswith(("scripts/check-file-size", "scripts/check-sorted", "scripts/commonplace-plugin", "scripts/test_check_sorted")):
            flags.add("repository")
        elif path in {"scripts/component-types.py", "scripts/provider-types.py", "scripts/test_provider_types.py"}:
            flags.update(["lint", "types"])
        elif path in {"scripts/check-examples.sh", "scripts/profiles.py"}:
            flags.update(["build", "ui"])
            examples.add("*")
            if base == "profiles.py":
                # The releases and the site find their apps with it too.
                flags.add("site")
                packages.update(PACKAGE)
        elif matches(path, *TOOLING_GLOBS):
            if path.endswith((".rs", ".toml", ".luau", ".sh", ".swift", ".py")):
                flags.add("repository")
        elif top == "patterns":
            flags.update(["build", "lint", "types"])
        elif path in {"rustfmt.toml", "taplo.toml"}:
            flags.add("lint")
        elif path == "clippy.toml":
            flags.update(["build", "lint"])
            select(TEST_PRODUCTS, "test")
        elif path == ".gitattributes":
            # Line endings reach what is built into the framework and the apps.
            flags.update(["build", "lint"])
            select(PRODUCTS, "ui")
        elif path in {"scripts/embed-dylibs.sh", "scripts/sign-app.sh"}:
            packages.add("macos")
        elif path == "scripts/draw-dmg-background.swift" or path.startswith("assets/macos/dmg/"):
            # The one disk image layout of Moonframe and every product.
            packages.add("macos")
            package(PRODUCTS, {"macos"})
        elif top == "homebrew" or path.startswith("assets/macos/"):
            packages.add("macos")
        elif path in {"scripts/release/gh-api.sh", "scripts/release/release-number.sh",
                      "scripts/release/released-app.sh", "scripts/release/wait-for-ci.sh",
                      "scripts/release/wait-for-moonframe.sh"}:
            flags.add("planner")
        elif path in {"scripts/release/split-symbols.sh", "scripts/release/symbolicate.py"}:
            flags.add("planner")  # scripts/ci/test_symbols.py runs them.
            if base == "split-symbols.sh":
                packages.update(PACKAGE)
                package(RELEASED)
        elif path.startswith("scripts/release/"):
            if base in {"apps.py", "check_moltis.py", "package-apps.sh", "render-app-casks.py", "sign-apps.sh",
                        "stamp-version.py", "update-homebrew.sh"}:
                flags.add("planner")  # Release tests under scripts/ci run them.
            if base == "version.sh":
                package(RELEASED)
            if "dmg" in base:
                package(PRODUCTS, {"macos"})
            if "macos" in base or "dmg" in base or "homebrew" in base:
                packages.add("macos")
            elif "windows" in base:
                packages.add("windows")
            elif "linux" in base:
                packages.add("linux")
            else:
                packages.update(PACKAGE)
        elif path in {"scripts/bundle-app.sh", "scripts/stage-app.sh", "scripts/stage-starter-plugins.sh", "scripts/install-linux-deps.sh"}:
            packages.update(["linux"] if "linux" in path else PACKAGE)
            if "linux" in path:
                flags.update(["build", "rune", "features"])
        elif luau_app(top, name) and "/providers/" not in path and not path.endswith((".rs", "Cargo.toml", "Cargo.lock")):
            flags.add("ui")
            examples.add(name)
            if released(top, name):
                bundles.update(PACKAGE)
            if base == "moonframe.toml":
                flags.add("site")
                packages.update(PACKAGE)
            if name == "t3-overview":
                flags.update(["lint", "t3"])
        elif path.startswith("app/providers/") and (base in {"provider.toml", "published.json"} or path.endswith(".sh")):
            flags.update(["ui", "catalogue", "repository"])
            examples.add("*")
            select(PRODUCTS, "ui")
        elif path == "app/plugins.toml":
            flags.update(["repository", "build"])
            packages.update(PACKAGE)
        elif path == "app/.luaurc":
            flags.update(["ui", "types", "catalogue"])
            examples.add("*")
        elif path.startswith("app/components/"):
            flags.update(["ui", "catalogue", "swift"])
            examples.add("*")
            select(PRODUCTS, "ui")
        elif top in {"app", "types"} and path.endswith(".luau"):
            flags.update(["ui", "catalogue"])
            examples.add("*")
            if top == "types":
                select(TYPED, "ui")
            elif name in {"mods", "providers"}:
                select(PRODUCTS, "ui")
        elif path.startswith("examples/plugins/") and path.endswith(".md"):
            continue
        elif path.startswith("examples/plugins/") and tested_plugin(sub.partition("/")[0]):
            plugin, _, inner = sub.partition("/")
            flags.add("ui")
            plugins.add(plugin)
            if inner.startswith("providers/") and path.endswith((".rs", "Cargo.toml", "Cargo.lock", ".wit")):
                provider_dirs.add(f"examples/plugins/{plugin}")
            if not inner.startswith("tests/"):  # scripts/stage-app.sh leaves them out.
                bundles.update(PACKAGE)
        elif path.startswith(("app/providers/", "apps/", "examples/")) and "/providers/" in path and path.endswith((".rs", "Cargo.toml", "Cargo.lock", ".wit")):
            directory = path.split("/providers/", 1)[0]
            if name in {"plugins", "portable"} or path.startswith("examples/helpdesk/"):
                # These providers also have native tests.
                flags.update(["lint", "providers", "build"])
            elif re.fullmatch(r"app|(apps|examples)/[a-z0-9_-]+", directory):
                provider_dirs.add(directory)
                if directory == "app" or released(top, name):
                    bundles.update(PACKAGE)
            else:
                full()
        elif luau_app(top, name) and "/providers/" in path:
            flags.add("ui")
            examples.add(name)
            if released(top, name):
                bundles.update(PACKAGE)
            if name == "t3-overview":
                flags.update(["lint", "t3"])
            if path.startswith("examples/studio/providers/data/"):
                flags.update(["lint", "moondata"])
        elif top == "crates" and (ROOT / top / name / "Cargo.toml").is_file():
            if name == "moonframe-rune" and base != "Cargo.toml":
                flags.add("rune")
                continue
            flags.update(["build", "lint"])
            select(consumers().get(name, ()), "test" if name in PRODUCT_TESTED else "ui")
            if name in dependencies("moonframe-rune") or name in {"moonframe", "moonframe-app"}:
                flags.add("rune")
            if name in {"moonframe", "moonframe-app"} or base == "Cargo.toml":
                flags.add("features")
            if name in {"moonframe-provider", "moonframe-providers"}:
                flags.add("providers")
            if name in dependencies("moonframe-pi"):
                flags.add("pi")
        elif top == "examples" or top == "assets":
            flags.update(["lint", "build", "rune", "providers", "site"])
            if path.startswith(("examples/plugins/machines/providers/", "examples/plugins/memory-usage/providers/")):
                flags.add("types")  # runs its test, against a fake sheprd or ps
            if top == "assets":
                select(PRODUCTS, "ui")
        elif path == "deny.toml":
            audits.update(["providers", "standalone"])
        elif path in {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "justfile"} or top in {".cargo", "wit"}:
            flags.update(["build", "lint", "providers", "features", "rune", "pi", "planner"])
            if path == "justfile":
                flags.update(["t3", "types"])
            if path == "rust-toolchain.toml":
                select(TEST_PRODUCTS)
            else:
                select(PRODUCTS, "ui")
        else:
            full()
    if "providers" in flags:
        provider_dirs.clear()
    if provider_dirs:
        flags.add("lint")
    # The executable every bundle holds, or the built-in app every bundle
    # stages (scripts/bundle-app.sh), whatever in it changed.
    if flags & {"build", "providers"} or "*" in examples or any(path.startswith("app/") for path in files or []):
        bundles.update(PACKAGE)
    if release:
        packages |= bundles
    if nightly:
        packages.clear()
        packaging.clear()
        audits.clear()  # The separate weekly advisory run covers dormant lockfiles.
    if "build" in flags:
        if "ui" in flags:
            flags.add("types")
        flags.discard("ui")
        flags.add("lint")
    smoke = sorted(app for app, mode in apps.items() if mode == "ui")
    rows = [{"app": app, "task": "test", "runner": runner}
            for app, mode in sorted(apps.items()) if mode == "test" for runner in TEST_PRODUCTS[app].runners]
    rows.extend({"app": app, "task": "package", "runner": runner}
                for app, runner in sorted(packaging))
    return {"smoke": smoke, "provider_dirs": sorted(provider_dirs), **{flag: flag in flags for flag in sorted(FLAGS)}, "products": rows,
            "examples": sorted(examples), "plugins": sorted(plugins), "package": sorted(packages), "audits": sorted(audits)}


def without_packages(result, runners=DESKTOP):
    """`result` less its packages for `runners`: every one on main, where
    release.yml builds what it ships, and macOS's on a pull request. An
    organization gets five hosted macOS jobs at once, and packages kept
    whole runs waiting for them."""
    return {**result, "package": [] if runners == DESKTOP else [family for family in result["package"] if family != "macos"],
            "products": [row for row in result["products"]
                         if row["task"] != "package" or row["runner"] not in runners]}


def required_jobs(result, event):
    required = {key for key, value in result.items() if value and key in FLAGS}
    required -= {"aar", "t3", "moondata", "types", "site", "planner", "pi", "providers", "catalogue"}
    if result["site"] or result["planner"]:
        required.add("repository")
    if result["smoke"]:
        required.add("smoke")
    if result["products"]:
        required.add("products")
    if result["audits"]:
        required.add("audits")
    if result["package"] and event == "pull_request":
        required.add("package")
    if "build" in required:
        required.add("checks-slow")
    names = {"guide": "wasm-guide", "build": "checks", "workflows": "zizmor"}
    return sorted(names.get(job, job) for job in required)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT).decode().split("\0")[:-1]


def has_commit(rev):
    return subprocess.run(["git", "cat-file", "-e", f"{rev}^{{commit}}"], cwd=ROOT,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0


def git_diff_files(start, end, *, symmetric=False):
    if not (has_commit(start) and has_commit(end)):
        return None
    spec = f"{start}...{end}" if symmetric else f"{start}..{end}"
    return git("diff", "--no-renames", "--name-only", "-z", spec)


def local(base):
    return sorted(set(git("diff", "--no-renames", "--name-only", "-z", base, "--") +
                      git("ls-files", "--others", "--exclude-standard", "-z")))


def api(path, query="."):
    return subprocess.check_output([ROOT / "scripts/release/gh-api.sh",
                                    f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}", "--jq", query], text=True)


def without_macos(result):
    """`result` without its macOS jobs, for a bot's pull request. Its code may
    not run on our own Macs, and an organization gets five hosted ones at once,
    which releases need: main's run checks macOS once it is merged."""
    return {**without_packages(result, (MAC,)), "mac": False, "swift": False,
            "products": [row for row in result["products"] if row["runner"] != MAC]}


def for_pull_request(result):
    """What the event's pull request checks of `result`: macOS packages only
    with the label. It is read now, not from the event, whose labels a re-run
    would find as they were, and only when there are packages to decide on."""
    bot = os.environ.get("BOT") == "true"
    fewer = without_macos(result) if bot else without_packages(result, (MAC,))
    if fewer == result or MACOS_LABEL in api(f"issues/{os.environ['NUMBER']}/labels", ".[].name").splitlines():
        return result
    if bot:
        print(f"::notice title=No macOS jobs::main checks macOS after the merge. To check it here, "
              f"add the {MACOS_LABEL} label, then push or re-run all jobs.")
    else:
        print(f"::notice title=No macOS packages::The release after the merge builds them. To build them here, "
              f"add the {MACOS_LABEL} label, then push or re-run all jobs.")
    return fewer


def event_files():
    env = os.environ
    if env["EVENT"] == "pull_request":
        start, end = env["BASE"], env["HEAD"]
        files = git_diff_files(start, end, symmetric=True)
        if files is not None:
            return files
    elif env["EVENT"] == "push":
        end = env["GITHUB_SHA"]
        passed = set(api("actions/workflows/ci.yml/runs?branch=main&event=push&status=success&per_page=100",
                         ".workflow_runs[].head_sha").splitlines())
        if has_commit(end):
            ancestors = subprocess.check_output(
                ["git", "rev-list", "--skip=1", end], cwd=ROOT, text=True).splitlines()
        else:
            ancestors = api(f"commits?sha={end}&per_page=100", ".[1:][].sha").splitlines()
        start = next((sha for sha in ancestors if sha in passed), None)
        if not start:
            return None
        files = git_diff_files(start, end)
        if files is not None:
            return files
    else:
        return None
    comparison = json.loads(api(f"compare/{start}...{end}", "{files: [.files[] | {filename,previous_filename}]}"))
    files = comparison["files"]
    if len(files) >= 300:
        return None
    return [name for item in files for name in item.values() if name]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--github", action="store_true")
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--all", action="store_true")
    parser.add_argument("files", nargs="*")
    args = parser.parse_args()
    paths = event_files() if args.github else None if args.all else args.files or local(args.base)
    result = plan(paths, nightly=os.getenv("EVENT") == "schedule")
    if args.github:
        if os.environ["EVENT"] == "pull_request":
            result = for_pull_request(result)
        else:
            result = without_packages(result)
        result.setdefault("mac", True)
        result["required"] = required_jobs(result, os.environ["EVENT"])
        with open(os.environ["GITHUB_OUTPUT"], "a") as output:
            for key, value in result.items():
                print(f"{key}={json.dumps(value, separators=(',', ':'))}", file=output)
    print(json.dumps({key: value for key, value in result.items() if value}, indent=2))
