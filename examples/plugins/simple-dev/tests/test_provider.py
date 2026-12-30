"""Unit and protocol tests for the Simple Dev process provider."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest

PROVIDER_DIR = Path(__file__).resolve().parents[1] / "providers" / "simple-dev"
PROVIDER_SCRIPT = PROVIDER_DIR / "simple_dev.py"
sys.path.insert(0, str(PROVIDER_DIR))
import simple_dev  # noqa: E402


def make_fake_checkout(root: Path) -> Path:
    checkout = root / "moonframe"
    (checkout / "apps" / "simple").mkdir(parents=True)
    (checkout / "apps" / "simple" / "moonframe.toml").write_text('[app]\nname = "simple"\n')
    (checkout / "justfile").write_text("default:\n\t@true\n")
    (checkout / "Cargo.toml").write_text('[workspace]\nmembers = []\n')
    return checkout


def write_executable(path: Path, body: str) -> Path:
    path.write_text("#!/usr/bin/env bash\n" + textwrap.dedent(body).lstrip())
    path.chmod(0o755)
    return path


class ValidationTests(unittest.TestCase):
    def test_validate_checkout_accepts_real_checkout(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            checkout = make_fake_checkout(Path(tmp))
            real, err = simple_dev.validate_checkout(str(checkout))
            self.assertIsNone(err)
            self.assertEqual(real, os.path.realpath(checkout))

    def test_validate_checkout_rejects_invalid_paths(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            empty = Path(tmp) / "not-moonframe"
            empty.mkdir()
            for bad in ("", "relative/path", "/nonexistent/checkout", str(empty), "/tmp/a\x00b", None, 42):
                real, err = simple_dev.validate_checkout(bad)
                self.assertIsNone(real)
                self.assertIsNotNone(err)

    def test_validate_component_name_blocks_injection_and_traversal(self) -> None:
        for ok in ("card", "chat-composer", "button_group", "v1.2"):
            name, err = simple_dev.validate_component_name(ok)
            self.assertIsNone(err)
            self.assertEqual(name, ok)
        for bad in ("", "   ", "../card", "-flag", "--help", "a; rm -rf /", "a/b", "card name", None):
            name, err = simple_dev.validate_component_name(bad)
            self.assertIsNone(name)
            self.assertIsNotNone(err)


class ProviderProtocolTests(unittest.TestCase):
    def _wait_until(self, predicate, timeout: float = 5.0) -> bool:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if predicate():
                return True
            time.sleep(0.02)
        return False

    def test_rejects_other_senders_and_unknown_actions(self) -> None:
        published: list[dict] = []
        engine = simple_dev.Engine(published.append)
        try:
            with tempfile.TemporaryDirectory() as tmp:
                checkout = make_fake_checkout(Path(tmp))
                # Messages from another mod or empty sender are ignored completely.
                engine.handle_envelope({
                    "from": "untrusted-mod",
                    "message": {"action": "run_check", "check": "luau", "cwd": str(checkout)},
                })
                engine.handle_envelope({
                    "from": "",
                    "message": {"action": "run_check", "check": "luau", "cwd": str(checkout)},
                })
                self.assertEqual(published, [])

                # Unknown actions report an error and execute nothing.
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "shell", "cmd": "rm -rf /"},
                })
                self.assertEqual(len(published), 1)
                self.assertIn("Unsupported action", published[-1]["error"])

                # Unknown check ids are rejected.
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "run_check", "check": "arbitrary", "cwd": str(checkout)},
                })
                self.assertIn("Unsupported check", published[-1]["error"])
        finally:
            engine.shutdown()

    def test_runs_allowlisted_checks_and_captures_duration_and_output(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkout = make_fake_checkout(root)
            log = root / "just.log"
            fake_just = write_executable(
                root / "just",
                f"""
                echo "$*" >> "{log}"
                echo "ran $*"
                exit 0
                """,
            )
            env_backup = os.environ.get("SIMPLE_DEV_JUST_BIN")
            os.environ["SIMPLE_DEV_JUST_BIN"] = str(fake_just)
            published: list[dict] = []
            engine = simple_dev.Engine(published.append)
            try:
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "run_check", "check": "luau", "cwd": str(checkout)},
                })
                self.assertTrue(self._wait_until(
                    lambda: published and published[-1]["checks"].get("luau", {}).get("status") == "passed"
                ))
                luau = published[-1]["checks"]["luau"]
                self.assertEqual(luau["exit_code"], 0)
                self.assertIsInstance(luau["duration_ms"], int)
                self.assertIn("ran types apps/simple", luau["output"])

                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "run_check", "check": "size_sort", "cwd": str(checkout)},
                })
                self.assertTrue(self._wait_until(
                    lambda: published[-1]["checks"].get("size_sort", {}).get("status") == "passed"
                ))
                ran = log.read_text().splitlines()
                self.assertEqual(ran, ["types apps/simple", "check-file-size", "check-sorted"])
            finally:
                engine.shutdown()
                if env_backup is None:
                    os.environ.pop("SIMPLE_DEV_JUST_BIN", None)
                else:
                    os.environ["SIMPLE_DEV_JUST_BIN"] = env_backup

    def test_launch_and_stop_dev_simple_isolated_and_cleans_up(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkout = make_fake_checkout(root)
            calls = root / "calls.log"
            pid_file = root / "dev.pid"
            fake_bin = write_executable(
                root / "fake-moonframe",
                f"""
                echo "$*" >> "{calls}"
                if [ "$3" = "app" ]; then
                    exit 0
                fi
                echo "$$" > "{pid_file}"
                echo "isolated XDG_STATE_HOME=$XDG_STATE_HOME"
                exec sleep 30
                """,
            )
            env_vars = {
                "SIMPLE_DEV_MOONFRAME_BIN": str(fake_bin),
                "XDG_CACHE_HOME": str(root / "xdg-cache"),
            }
            saved = {k: os.environ.get(k) for k in env_vars}
            os.environ.update(env_vars)
            published: list[dict] = []
            engine = simple_dev.Engine(published.append)
            try:
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "launch_dev", "cwd": str(checkout)},
                })
                self.assertTrue(self._wait_until(
                    lambda: published and (published[-1]["dev"] or {}).get("status") == "running"
                ))
                dev = published[-1]["dev"]
                pid = dev["pid"]
                self.assertIsInstance(pid, int)
                self.assertIn("xdg-cache/moonframe/simple-dev/", dev["profile_dir"])
                # Verify process is alive before stop.
                os.kill(pid, 0)

                engine.handle_envelope({"from": "simple-dev", "message": {"action": "stop_dev"}})
                self.assertTrue(self._wait_until(
                    lambda: (published[-1]["dev"] or {}).get("status") == "stopped"
                ))
                # Verify child process was actually terminated.
                with self.assertRaises(ProcessLookupError):
                    os.kill(pid, 0)
            finally:
                engine.shutdown()
                for k, v in saved.items():
                    if v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = v

    def test_screenshot_stages_preview_in_image_cache(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkout = make_fake_checkout(root)
            fake_just = write_executable(
                root / "just",
                """
                if [ "$1" = "component-shot" ]; then
                    mkdir -p "$(dirname "$3")"
                    printf '\\211PNG\\r\\n\\032\\nfake' > "$3"
                    echo "$3"
                    exit 0
                fi
                exit 1
                """,
            )
            env_vars = {
                "SIMPLE_DEV_JUST_BIN": str(fake_just),
                "XDG_CACHE_HOME": str(root / "xdg-cache"),
            }
            saved = {k: os.environ.get(k) for k in env_vars}
            os.environ.update(env_vars)
            published: list[dict] = []
            engine = simple_dev.Engine(published.append)
            try:
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {
                        "action": "screenshot",
                        "cwd": str(checkout),
                        "mode": "component",
                        "component": "card",
                    },
                })
                self.assertTrue(self._wait_until(
                    lambda: published and (published[-1]["shot"] or {}).get("status") == "done"
                ))
                shot = published[-1]["shot"]
                self.assertTrue(shot["path"].endswith("target/components/card.png"))
                self.assertIsNotNone(shot["preview"])
                self.assertIn("xdg-cache/moonframe/images/simple-dev-", shot["preview"])
                self.assertTrue(os.path.isfile(shot["preview"]))
            finally:
                engine.shutdown()
                for k, v in saved.items():
                    if v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = v

    def test_process_exits_cleanly_on_stdin_eof(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            res = subprocess.run(
                [sys.executable, "-IB", str(PROVIDER_SCRIPT)],
                input="",
                capture_output=True,
                text=True,
                timeout=10,
                env={**os.environ, "XDG_CACHE_HOME": tmp},
            )
            self.assertEqual(res.returncode, 0)
            lines = [json.loads(line) for line in res.stdout.splitlines() if line.strip()]
            self.assertEqual(len(lines), 1)
            self.assertTrue(lines[0]["available"])
            self.assertEqual(lines[0]["checks"], {})

    def test_restarted_check_is_not_overwritten_by_stale_worker(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkout = make_fake_checkout(root)
            marker = root / "runs.count"
            fake_just = write_executable(
                root / "just",
                f"""
                if [ ! -f "{marker}" ]; then
                    echo 1 > "{marker}"
                    trap 'sleep 0.15; echo stale-exit; exit 1' TERM
                    sleep 5 &
                    wait $!
                    exit 1
                fi
                sleep 0.35
                echo fresh-ok
                exit 0
                """,
            )
            env_backup = os.environ.get("SIMPLE_DEV_JUST_BIN")
            os.environ["SIMPLE_DEV_JUST_BIN"] = str(fake_just)
            published: list[dict] = []
            engine = simple_dev.Engine(published.append)
            try:
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "run_check", "check": "luau", "cwd": str(checkout)},
                })
                self.assertTrue(self._wait_until(lambda: marker.is_file()))
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "stop_check", "check": "luau"},
                })
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "run_check", "check": "luau", "cwd": str(checkout)},
                })
                self.assertTrue(
                    self._wait_until(
                        lambda: published and published[-1]["checks"].get("luau", {}).get("status") == "passed",
                        timeout=5.0,
                    )
                )
                luau = published[-1]["checks"]["luau"]
                self.assertEqual(luau["exit_code"], 0)
                self.assertIn("fresh-ok", luau["output"])
                self.assertNotIn("stale-exit", luau["output"])
            finally:
                engine.shutdown()
                if env_backup is None:
                    os.environ.pop("SIMPLE_DEV_JUST_BIN", None)
                else:
                    os.environ["SIMPLE_DEV_JUST_BIN"] = env_backup

    def test_simple_tests_runs_cargo_build_even_when_old_binary_exists(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkout = make_fake_checkout(root)
            old_bin = checkout / "target" / "debug" / "moonframe"
            old_bin.parent.mkdir(parents=True)
            write_executable(old_bin, "exit 0\n")
            cargo_log = root / "cargo.log"
            fake_cargo = write_executable(
                root / "cargo",
                f"""
                echo "$*" >> "{cargo_log}"
                exit 0
                """,
            )
            fake_just = write_executable(root / "just", "exit 0\n")
            env_vars = {
                "SIMPLE_DEV_CARGO_BIN": str(fake_cargo),
                "SIMPLE_DEV_JUST_BIN": str(fake_just),
                "SIMPLE_DEV_MOONFRAME_BIN": None,
            }
            saved = {k: os.environ.get(k) for k in env_vars}
            for k, v in env_vars.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v
            published: list[dict] = []
            engine = simple_dev.Engine(published.append)
            try:
                engine.handle_envelope({
                    "from": "simple-dev",
                    "message": {"action": "run_check", "check": "simple_tests", "cwd": str(checkout)},
                })
                self.assertTrue(
                    self._wait_until(
                        lambda: published and published[-1]["checks"].get("simple_tests", {}).get("status") == "passed",
                        timeout=5.0,
                    )
                )
                self.assertTrue(cargo_log.is_file())
                self.assertIn("build --quiet --locked -p moonframe-app", cargo_log.read_text())
            finally:
                engine.shutdown()
                for k, v in saved.items():
                    if v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = v


if __name__ == "__main__":
    unittest.main()
