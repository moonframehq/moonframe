"""Run each product's checks and build its release binaries."""
import argparse
import json
import os
import platform
import re
import subprocess
import sys

from plan import PRODUCTS, ROOT, STANDALONE, TEST_PRODUCTS, TYPED


def run(*args):
    subprocess.run(args, cwd=directory, check=True)


def package():
    if app == "lumen":
        run("bash", "scripts/release/package.sh")
        return
    binary = "msgvault-moonframe" if app == "msgvault" else app
    if sys.platform == "darwin":
        targets = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
        run("rustup", "target", "add", *targets)
        for target in targets:
            run("cargo", "build", "--release", "--locked", "-p", PRODUCTS[app].main, "--target", target)
            run("bash", "../../scripts/release/split-symbols.sh", f"../../target/{target}/release/{binary}",
                target, "symbols")
        run("bash", "scripts/release/package-macos.sh", "dist",
            *(f"../../target/{t}/release/stripped/{binary}" for t in targets))
    else:
        win = sys.platform == "win32"
        arch = "aarch64" if platform.machine() in ("arm64", "aarch64") else "x86_64"
        target = f"{arch}-" + ("pc-windows-msvc" if win else "unknown-linux-gnu")
        # Windows searches System32 before PATH for a bare "bash", picking
        # the WSL launcher. Resolve Git Bash before starting the release build.
        bash = "bash"
        if win:
            bash = subprocess.check_output(["cygpath", "-w", "/usr/bin/bash.exe"], text=True).strip()
        run("cargo", "build", "--release", "--locked", "-p", PRODUCTS[app].main, "--target", target)
        release = f"../../target/{target}/release"
        name = binary + (".exe" if win else "")
        run(bash, "../../scripts/release/split-symbols.sh", f"{release}/{name}", target, "symbols")
        run(bash, "scripts/release/package-archive.sh", target, f"{release}/stripped/{name}", "dist")


def execute():
    if task == "matrix":
        rows = [{"app": app, "task": args.mode, "runner": runner}
                for runner in runners if args.runner in ("all", runner)]
        if not rows:
            parser.error("unsupported platform for this product")
        # As plan.py writes them: products.yml looks for one row by its text.
        print(json.dumps(rows, separators=(",", ":")))
    elif task == "build":
        run("cargo", "build", "--release", "--locked", "-p", PRODUCTS[app].main)
    elif task == "package":
        package()
    elif task in ("test", "ui"):
        if app in STANDALONE:
            nightly = re.search(r'^nightly_toolchain := "(nightly-[0-9-]+)"$', (ROOT / "justfile").read_text(), re.M)
            run("cargo", "+" + nightly[1], "fmt", "--all", "--check")
        elif sys.platform == "darwin":
            if app in TYPED:
                run("just", "types")
            if task == "test":
                run("just", "format-check")
        if task == "test":
            run("cargo", "clippy", "--locked", "-p", f"{app}*", "--all-targets", "--", "-D", "warnings")
            # Moonmail times calendar renders and archive writes. Run one test
            # at a time on shared runners, keeping each test's own workers.
            test_args = ["--", "--test-threads=1"] if app == "moonmail" else []
            # Every failure in one run: a runner can take an hour to get.
            run("cargo", "test", "--locked", "--no-fail-fast", "-p", f"{app}*", *test_args)
            if app == "mooncast" and sys.platform == "darwin":
                run("just", "plugins")
            if app == "moonmux" and sys.platform in ("darwin", "linux"):
                run("just", "features")
            if app == "moonbase":
                run("cargo", "clippy", "--locked", "-p", "moonbase", "--no-default-features",
                    "--all-targets", "--", "-D", "warnings")
                run("cargo", "test", "--locked", "-p", "moonbase", "--no-default-features")
            if app == "moonmail":
                run("cargo", "clippy", "--locked", "-p", "moonmail-app", "--all-targets",
                    "--features", "read-only", "--", "-D", "warnings")
                run("cargo", "test", "--locked", "-p", "moonmail-network", "-p",
                    "moonmail-calendar", "--lib", "--features", "read-only")
        if app in STANDALONE:
            run("cargo", "clippy", "--locked", "--all-targets", "--all-features", "--", "-D", "warnings")
            run("cargo", "test", "--locked", "--all-features")
            if app == "lumen":
                run("cargo", "build", "--locked", "--all-features", "--bins")
                target = os.environ.get("CARGO_TARGET_DIR", "target")
                os.environ["LM_TEST_BIN_DIR"] = os.path.join(target, "debug")
                run(sys.executable, "-B", "-m", "unittest", "discover", "-s", "bench")
            return
        if app == "msgvault":
            os.environ["MSGVAULT_DEMO"] = "1"
        # Only the shared UI job overrides the workspace's graphics optimizations.
        config = ["--config", 'profile.dev.package."*".opt-level=0'] if task == "ui" else []
        run("cargo", *config, "run", "--locked", "-p", PRODUCTS[app].main, "--", "--check", "--no-user")
    else:
        run("just", task, *args.extra)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", choices=sorted(TEST_PRODUCTS))
    parser.add_argument("task", nargs="?", default="run")
    parser.add_argument("--runner", default="all")
    parser.add_argument("--mode", choices=["build", "test", "package"], default="build")
    parser.add_argument("extra", nargs="*")
    args = parser.parse_args()
    app, task = args.app, args.task
    mode = args.mode if task == "matrix" else task
    if app in STANDALONE and mode not in {"test", "package"}:
        parser.error(f"{app} only supports test and package")
    if not TEST_PRODUCTS[app].released and "package" in (task, args.mode):
        parser.error(f"{app} is not released, so it has no package")
    directory = ROOT / "apps" / app
    runners = TEST_PRODUCTS[app].package_runners if mode == "package" else TEST_PRODUCTS[app].runners
    try:
        execute()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
