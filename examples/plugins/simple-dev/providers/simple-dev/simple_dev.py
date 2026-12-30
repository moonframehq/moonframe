"""Process provider for the Simple Dev plugin (`app["simple-dev"]`).

Accepts only explicit user-triggered messages from the `simple-dev` mod:
  {"action": "launch_dev", "cwd": ABS_CHECKOUT}
  {"action": "stop_dev"}
  {"action": "run_check", "check": "luau"|"size_sort"|"simple_tests", "cwd": ABS_CHECKOUT}
  {"action": "stop_check", "check": "luau"|"size_sort"|"simple_tests"}
  {"action": "screenshot", "cwd": ABS_CHECKOUT, "mode": "window"|"component", "component"?: NAME}
  {"action": "clear_error"}

Design invariants:
- Idle until a message arrives: no timers, no watchers, no polling loops.
- Validates every target path is a real moonframe checkout containing
  `apps/simple/moonframe.toml`, `justfile`, and `Cargo.toml`.
- Fixed allowlist of actions and argv lists; `shell=False` everywhere.
- Isolates dev Simple under `$XDG_CACHE_HOME/moonframe/simple-dev/<slug>/`
  with its own `--user`, `XDG_STATE_HOME`, and `XDG_CACHE_HOME`.
- Terminates every child process group cleanly on stop or stdin close.
"""

from __future__ import annotations

import atexit
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True

ALLOWED_SENDERS = frozenset({"simple-dev"})
ALLOWED_CHECKS = frozenset({"luau", "size_sort", "simple_tests"})
ALLOWED_SHOT_MODES = frozenset({"window", "component"})
COMPONENT_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$")
ANSI_ESCAPE_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")

MAX_OUTPUT_CHARS = 20_000
MAX_IMAGE_BYTES = 16 * 1024 * 1024
PUBLISH_INTERVAL_S = 0.12

EXTRA_BIN_DIRS = (
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
)


def extra_path_entries() -> list[str]:
    home = os.path.expanduser("~")
    candidates = [
        os.path.join(home, ".cargo", "bin"),
        os.path.join(home, ".local", "bin"),
        *EXTRA_BIN_DIRS,
    ]
    current = os.environ.get("PATH", "").split(os.pathsep) if os.environ.get("PATH") else []
    seen: set[str] = set()
    result: list[str] = []
    for entry in [*current, *candidates]:
        if entry and entry not in seen:
            seen.add(entry)
            result.append(entry)
    return result


def tool_env(extra: dict[str, str] | None = None) -> dict[str, str]:
    env = os.environ.copy()
    env["PATH"] = os.pathsep.join(extra_path_entries())
    if extra:
        env.update(extra)
    return env


def find_tool(name: str, env_override: str | None = None) -> str | None:
    if env_override:
        override = os.environ.get(env_override)
        if override:
            if os.path.isfile(override) and os.access(override, os.X_OK):
                return override
            return None
    for directory in extra_path_entries():
        candidate = os.path.join(directory, name)
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return None


def xdg_cache_dir() -> Path:
    xdg = os.environ.get("XDG_CACHE_HOME")
    if xdg and os.path.isabs(xdg):
        return Path(xdg)
    return Path.home() / ".cache"


def image_cache_dir() -> Path:
    return xdg_cache_dir() / "moonframe" / "images"


def validate_checkout(path: object) -> tuple[str | None, str | None]:
    """Return `(realpath, None)` iff `path` is a real moonframe checkout."""
    if not isinstance(path, str) or not path or "\x00" in path:
        return None, "Checkout path is missing."
    if not os.path.isabs(path):
        return None, "Checkout path must be absolute."
    try:
        real = os.path.realpath(path)
    except OSError as error:
        return None, f"Cannot resolve checkout path: {error}"
    if not os.path.isdir(real):
        return None, "Checkout directory does not exist."
    manifest = os.path.join(real, "apps", "simple", "moonframe.toml")
    if not os.path.isfile(manifest):
        return None, "Not a moonframe checkout (missing apps/simple/moonframe.toml)."
    if not os.path.isfile(os.path.join(real, "justfile")):
        return None, "Not a moonframe checkout (missing justfile)."
    if not os.path.isfile(os.path.join(real, "Cargo.toml")):
        return None, "Not a moonframe checkout (missing Cargo.toml)."
    return real, None


def validate_component_name(name: object) -> tuple[str | None, str | None]:
    if not isinstance(name, str) or not name.strip():
        return None, "Enter a component name first."
    cleaned = name.strip()
    if ".." in cleaned or not COMPONENT_NAME_RE.fullmatch(cleaned):
        return None, "Component name may only contain letters, digits, '.', '_' and '-'."
    return cleaned, None


def isolated_dev_dir(cwd: str) -> Path:
    base = re.sub(r"[^A-Za-z0-9_-]+", "-", os.path.basename(cwd.rstrip(os.sep)) or "checkout").strip("-")
    digest = hashlib.sha256(cwd.encode("utf-8")).hexdigest()[:10]
    slug = f"{base[:32] or 'checkout'}-{digest}"
    root = xdg_cache_dir() / "moonframe" / "simple-dev" / slug
    for sub in ("user", "state", "cache"):
        folder = root / sub
        folder.mkdir(parents=True, exist_ok=True)
        try:
            os.chmod(folder, 0o700)
        except OSError:
            pass
    return root


def strip_ansi(text: str) -> str:
    return ANSI_ESCAPE_RE.sub("", text).replace("\r\n", "\n").replace("\r", "\n")


def append_bounded(buf: str, chunk: str, limit: int = MAX_OUTPUT_CHARS) -> str:
    combined = buf + strip_ansi(chunk)
    if len(combined) <= limit:
        return combined
    return "…(truncated)\n" + combined[-limit:]


def last_non_empty_line(text: str, fallback: str) -> str:
    for line in reversed(text.splitlines()):
        stripped = line.strip()
        if stripped:
            return stripped[:240]
    return fallback


def terminate_process(proc: subprocess.Popen[str] | None, grace: float = 2.0) -> None:
    if proc is None or proc.poll() is not None:
        return
    try:
        if os.name == "posix":
            os.killpg(proc.pid, signal.SIGTERM)
        else:
            proc.terminate()
    except OSError:
        try:
            proc.terminate()
        except OSError:
            return
    try:
        proc.wait(timeout=grace)
        return
    except subprocess.TimeoutExpired:
        pass
    try:
        if os.name == "posix":
            os.killpg(proc.pid, signal.SIGKILL)
        else:
            proc.kill()
    except OSError:
        try:
            proc.kill()
        except OSError:
            pass
    try:
        proc.wait(timeout=1.0)
    except subprocess.TimeoutExpired:
        pass


def stage_image_preview(src: str, seq: int) -> str | None:
    """Copy a screenshot PNG into Moonframe's image cache for `ui.image`."""
    try:
        size = os.path.getsize(src)
    except OSError:
        return None
    if size <= 0 or size > MAX_IMAGE_BYTES:
        return None
    cache = image_cache_dir()
    try:
        cache.mkdir(parents=True, exist_ok=True)
        for old in cache.glob("simple-dev-*.png"):
            try:
                old.unlink()
            except OSError:
                pass
        dest = cache / f"simple-dev-{os.getpid()}-{seq}.png"
        shutil.copy2(src, dest)
        return str(dest)
    except OSError:
        return None


def resolve_binary(cwd: str, prefer_debug: bool = False) -> str | None:
    override = os.environ.get("SIMPLE_DEV_MOONFRAME_BIN")
    if override:
        return override if os.path.isfile(override) and os.access(override, os.X_OK) else None
    target_dir = os.environ.get("CARGO_TARGET_DIR") or os.path.join(cwd, "target")
    order = ("debug", "release") if prefer_debug else ("release", "debug")
    for profile in order:
        candidate = os.path.join(target_dir, profile, "moonframe")
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return None


def release_binary_path(cwd: str) -> str:
    override = os.environ.get("SIMPLE_DEV_MOONFRAME_BIN")
    if override:
        return override
    target_dir = os.environ.get("CARGO_TARGET_DIR") or os.path.join(cwd, "target")
    return os.path.join(target_dir, "release", "moonframe")


class Engine:
    def __init__(self, emit):
        self._emit = emit
        self._lock = threading.RLock()
        self._emit_lock = threading.Lock()
        self._shutdown = False
        self._shot_seq = 0

        self._dev_proc: subprocess.Popen[str] | None = None
        self._dev_stop = False
        self._dev_gen = 0

        self._check_procs: dict[str, subprocess.Popen[str]] = {}
        self._check_stops: dict[str, bool] = {}
        self._check_gen: dict[str, int] = {}

        self._shot_proc: subprocess.Popen[str] | None = None
        self._shot_stop = False

        self._tools = {
            "just": find_tool("just", "SIMPLE_DEV_JUST_BIN") is not None,
            "cargo": find_tool("cargo", "SIMPLE_DEV_CARGO_BIN") is not None,
        }
        self._dev: dict | None = None
        self._checks: dict[str, dict] = {}
        self._shot: dict | None = None
        self._error: str | None = None

    def snapshot(self) -> dict:
        with self._lock:
            return {
                "available": True,
                "reason": None,
                "tools": dict(self._tools),
                "dev": dict(self._dev) if self._dev is not None else None,
                "checks": {k: dict(v) for k, v in self._checks.items()},
                "shot": dict(self._shot) if self._shot is not None else None,
                "error": self._error,
            }

    def publish(self) -> None:
        state = self.snapshot()
        with self._emit_lock:
            self._emit(state)

    def _set_error(self, message: str | None) -> None:
        with self._lock:
            self._error = message
        self.publish()

    def handle_envelope(self, envelope: object) -> None:
        if not isinstance(envelope, dict):
            return
        sender = envelope.get("from")
        if sender not in ALLOWED_SENDERS:
            return
        self.handle(envelope.get("message"))

    def handle(self, msg: object) -> None:
        if not isinstance(msg, dict):
            return
        action = msg.get("action")
        if action == "clear_error":
            self._set_error(None)
            return
        if action == "launch_dev":
            self._start_dev(msg.get("cwd"))
            return
        if action == "stop_dev":
            self._stop_dev()
            return
        if action == "run_check":
            self._start_check(msg.get("check"), msg.get("cwd"))
            return
        if action == "stop_check":
            self._stop_check(msg.get("check"))
            return
        if action == "screenshot":
            self._start_screenshot(msg.get("cwd"), msg.get("mode"), msg.get("component"))
            return
        self._set_error(f"Unsupported action: {action!r}")

    def _spawn(self, argv: list[str], cwd: str, env: dict[str, str]) -> subprocess.Popen[str]:
        return subprocess.Popen(
            argv,
            cwd=cwd,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
            shell=False,
            start_new_session=True,
        )

    def _stream_proc(self, proc: subprocess.Popen[str], on_chunk) -> int:
        assert proc.stdout is not None
        last_pub = time.monotonic()
        pending = ""
        try:
            for line in proc.stdout:
                pending += line
                now = time.monotonic()
                if now - last_pub >= PUBLISH_INTERVAL_S:
                    on_chunk(pending, publish=True)
                    pending = ""
                    last_pub = now
            if pending:
                on_chunk(pending, publish=False)
        finally:
            try:
                proc.stdout.close()
            except OSError:
                pass
        return proc.wait()

    # -- Dev Simple ---------------------------------------------------------

    def _start_dev(self, cwd_raw: object) -> None:
        cwd, err = validate_checkout(cwd_raw)
        if err or cwd is None:
            self._set_error(err)
            return
        cargo_bin = find_tool("cargo", "SIMPLE_DEV_CARGO_BIN")
        override_bin = os.environ.get("SIMPLE_DEV_MOONFRAME_BIN")
        if not override_bin and not cargo_bin:
            self._set_error("`cargo` was not found in PATH.")
            return

        with self._lock:
            old = self._dev_proc
            self._dev_stop = True
            self._dev_gen += 1
            gen = self._dev_gen
            self._error = None

        if old is not None:
            terminate_process(old)

        iso = isolated_dev_dir(cwd)
        with self._lock:
            if gen != self._dev_gen or self._shutdown:
                return
            self._dev_stop = False
            self._dev_proc = None
            self._dev = {
                "status": "building",
                "cwd": cwd,
                "pid": None,
                "profile_dir": str(iso),
                "log": "Preparing isolated dev Simple…\n",
                "duration_ms": None,
                "error": None,
            }
        self.publish()

        threading.Thread(
            target=self._run_dev_worker,
            args=(gen, cwd, iso, cargo_bin, override_bin),
            daemon=True,
        ).start()

    def _run_dev_worker(
        self,
        gen: int,
        cwd: str,
        iso: Path,
        cargo_bin: str | None,
        override_bin: str | None,
    ) -> None:
        started = time.monotonic()
        env = tool_env()

        def append_log(chunk: str, publish: bool = True) -> None:
            with self._lock:
                if gen != self._dev_gen or self._dev is None:
                    return
                self._dev["log"] = append_bounded(self._dev["log"], chunk)
            if publish:
                self.publish()

        def fail_dev(reason: str) -> None:
            elapsed = int((time.monotonic() - started) * 1000)
            with self._lock:
                if gen != self._dev_gen or self._dev is None:
                    return
                self._dev_proc = None
                self._dev["status"] = "stopped" if self._dev_stop else "failed"
                self._dev["pid"] = None
                self._dev["duration_ms"] = elapsed
                self._dev["error"] = None if self._dev_stop else reason
            self.publish()

        try:
            if not override_bin:
                assert cargo_bin is not None
                append_log("$ cargo build --release -p moonframe-app\n")
                proc = self._spawn([cargo_bin, "build", "--release", "-p", "moonframe-app"], cwd, env)
                with self._lock:
                    if gen != self._dev_gen or self._dev_stop or self._shutdown:
                        terminate_process(proc)
                        return
                    self._dev_proc = proc
                rc = self._stream_proc(proc, append_log)
                with self._lock:
                    self._dev_proc = None
                    if gen != self._dev_gen or self._dev_stop or self._shutdown:
                        fail_dev("Stopped.")
                        return
                if rc != 0:
                    log_text = self._dev["log"] if self._dev else ""
                    fail_dev(last_non_empty_line(log_text, f"cargo build exited with {rc}"))
                    return

            binary = release_binary_path(cwd)
            if not (os.path.isfile(binary) and os.access(binary, os.X_OK)):
                fail_dev(f"Built binary not found at {binary}")
                return

            iso_user = str(iso / "user")
            iso_state = str(iso / "state")
            iso_cache = str(iso / "cache")
            iso_env = tool_env({"XDG_STATE_HOME": iso_state, "XDG_CACHE_HOME": iso_cache})

            # Remove any stale profile link in the isolated dir, then link this checkout's apps/simple.
            subprocess.run(
                [binary, "--user", iso_user, "app", "remove", "simple", "--force"],
                cwd=cwd,
                env=iso_env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                shell=False,
                check=False,
            )
            link_res = subprocess.run(
                [binary, "--user", iso_user, "app", "link", os.path.join(cwd, "apps", "simple"), "--yes"],
                cwd=cwd,
                env=iso_env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                errors="replace",
                shell=False,
                check=False,
            )
            if link_res.stdout:
                append_log(link_res.stdout, publish=False)
            if link_res.returncode != 0:
                fail_dev(last_non_empty_line(link_res.stdout or "", "Failed to link apps/simple"))
                return

            append_log("$ moonframe --user <isolated> --profile simple --dev\n", publish=False)
            proc = self._spawn([binary, "--user", iso_user, "--profile", "simple", "--dev"], cwd, iso_env)
            build_ms = int((time.monotonic() - started) * 1000)
            with self._lock:
                if gen != self._dev_gen or self._dev_stop or self._shutdown:
                    terminate_process(proc)
                    return
                self._dev_proc = proc
                if self._dev is not None:
                    self._dev["status"] = "running"
                    self._dev["pid"] = proc.pid
                    self._dev["duration_ms"] = build_ms
            self.publish()

            rc = self._stream_proc(proc, append_log)
            with self._lock:
                if gen != self._dev_gen or self._dev is None:
                    return
                self._dev_proc = None
                self._dev["pid"] = None
                if self._dev_stop or rc == 0:
                    self._dev["status"] = "stopped"
                    self._dev["error"] = None
                else:
                    self._dev["status"] = "failed"
                    self._dev["error"] = last_non_empty_line(self._dev["log"], f"Dev Simple exited with {rc}")
            self.publish()
        except OSError as error:
            fail_dev(str(error))

    def _stop_dev(self) -> None:
        with self._lock:
            self._dev_stop = True
            proc = self._dev_proc
        if proc is not None:
            terminate_process(proc)
        with self._lock:
            self._dev_proc = None
            if self._dev is not None:
                self._dev["status"] = "stopped"
                self._dev["pid"] = None
                self._dev["error"] = None
        self.publish()

    # -- Checks -------------------------------------------------------------

    def _start_check(self, check_id: object, cwd_raw: object) -> None:
        if not isinstance(check_id, str) or check_id not in ALLOWED_CHECKS:
            self._set_error(f"Unsupported check: {check_id!r}")
            return
        cwd, err = validate_checkout(cwd_raw)
        if err or cwd is None:
            self._set_error(err)
            return

        just_bin = find_tool("just", "SIMPLE_DEV_JUST_BIN")
        cargo_bin = find_tool("cargo", "SIMPLE_DEV_CARGO_BIN")
        if not just_bin:
            self._set_error("`just` was not found in PATH.")
            return

        labels = {
            "luau": "just types apps/simple",
            "size_sort": "just check-file-size && just check-sorted",
            "simple_tests": "Simple --check & just test-plugins",
        }

        with self._lock:
            existing = self._check_procs.get(check_id)
            if existing is not None and existing.poll() is None:
                return
            gen = self._check_gen.get(check_id, 0) + 1
            self._check_gen[check_id] = gen
            self._check_stops[check_id] = False
            self._error = None
            self._checks[check_id] = {
                "id": check_id,
                "status": "running",
                "cwd": cwd,
                "command": labels[check_id],
                "duration_ms": None,
                "exit_code": None,
                "output": "",
            }
        self.publish()

        threading.Thread(
            target=self._run_check_worker,
            args=(check_id, gen, cwd, just_bin, cargo_bin),
            daemon=True,
        ).start()

    def _is_stale_check(self, check_id: str, gen: int) -> bool:
        with self._lock:
            return self._check_gen.get(check_id) != gen or self._check_stops.get(check_id, False) or self._shutdown

    def _run_check_step(
        self,
        check_id: str,
        gen: int,
        argv: list[str],
        cwd: str,
        env: dict[str, str],
        header: str,
    ) -> int:
        def append(chunk: str, publish: bool = True) -> None:
            with self._lock:
                if self._check_gen.get(check_id) != gen:
                    return
                entry = self._checks.get(check_id)
                if entry is None:
                    return
                entry["output"] = append_bounded(entry["output"], chunk)
            if publish:
                self.publish()

        if self._is_stale_check(check_id, gen):
            return -1
        append(f"$ {header}\n", publish=True)
        proc = self._spawn(argv, cwd, env)
        with self._lock:
            if self._check_gen.get(check_id) != gen or self._check_stops.get(check_id) or self._shutdown:
                terminate_process(proc)
                return -1
            self._check_procs[check_id] = proc
        rc = self._stream_proc(proc, append)
        with self._lock:
            if self._check_gen.get(check_id) == gen and self._check_procs.get(check_id) is proc:
                self._check_procs.pop(check_id, None)
        return rc

    def _run_check_worker(self, check_id: str, gen: int, cwd: str, just_bin: str, cargo_bin: str | None) -> None:
        started = time.monotonic()
        env = tool_env()
        rc = 0
        try:
            if check_id == "luau":
                rc = self._run_check_step(check_id, gen, [just_bin, "types", "apps/simple"], cwd, env, "just types apps/simple")
            elif check_id == "size_sort":
                rc = self._run_check_step(check_id, gen, [just_bin, "check-file-size"], cwd, env, "just check-file-size")
                if rc == 0 and not self._is_stale_check(check_id, gen):
                    rc = self._run_check_step(check_id, gen, [just_bin, "check-sorted"], cwd, env, "just check-sorted")
            elif check_id == "simple_tests":
                rc = self._run_simple_tests(check_id, gen, cwd, just_bin, cargo_bin, env)
        except OSError as error:
            with self._lock:
                if self._check_gen.get(check_id) == gen:
                    entry = self._checks.get(check_id)
                    if entry is not None:
                        entry["output"] = append_bounded(entry["output"], f"{error}\n")
            rc = 1

        elapsed = int((time.monotonic() - started) * 1000)
        with self._lock:
            if self._check_gen.get(check_id) != gen:
                return
            self._check_procs.pop(check_id, None)
            entry = self._checks.get(check_id)
            if entry is not None:
                stopped = self._check_stops.get(check_id, False)
                entry["duration_ms"] = elapsed
                entry["exit_code"] = None if stopped else rc
                if stopped:
                    entry["status"] = "stopped"
                elif rc == 0:
                    entry["status"] = "passed"
                else:
                    entry["status"] = "failed"
        self.publish()

    def _run_simple_tests(
        self,
        check_id: str,
        gen: int,
        cwd: str,
        just_bin: str,
        cargo_bin: str | None,
        env: dict[str, str],
    ) -> int:
        override_bin = os.environ.get("SIMPLE_DEV_MOONFRAME_BIN")
        if override_bin and os.path.isfile(override_bin):
            binary: str | None = override_bin
        else:
            if not cargo_bin:
                with self._lock:
                    if self._check_gen.get(check_id) == gen:
                        entry = self._checks.get(check_id)
                        if entry is not None:
                            entry["output"] = append_bounded(entry["output"], "`cargo` was not found in PATH.\n")
                return 1
            rc = self._run_check_step(
                check_id,
                gen,
                [cargo_bin, "build", "--quiet", "--locked", "-p", "moonframe-app"],
                cwd,
                env,
                "cargo build --quiet --locked -p moonframe-app",
            )
            if rc != 0 or self._is_stale_check(check_id, gen):
                return rc
            binary = resolve_binary(cwd, prefer_debug=True)
            if binary is None:
                return 1

        with tempfile.TemporaryDirectory(prefix="simple-dev-check-") as tmp:
            iso_env = tool_env({
                "XDG_STATE_HOME": os.path.join(tmp, "state"),
                "XDG_CACHE_HOME": os.path.join(tmp, "cache"),
            })
            rc = self._run_check_step(
                check_id,
                gen,
                [binary, "--user", tmp, "app", "link", os.path.join(cwd, "apps", "simple"), "--yes"],
                cwd,
                iso_env,
                "moonframe --user <tmp> app link apps/simple --yes",
            )
            if rc != 0 or self._is_stale_check(check_id, gen):
                return rc
            rc = self._run_check_step(
                check_id,
                gen,
                [binary, "--user", tmp, "--profile", "simple", "--check"],
                cwd,
                iso_env,
                "moonframe --user <tmp> --profile simple --check",
            )
            if rc != 0 or self._is_stale_check(check_id, gen):
                return rc

        test_env = tool_env({"MOONFRAME": binary})
        return self._run_check_step(check_id, gen, [just_bin, "test-plugins"], cwd, test_env, "just test-plugins")

    def _stop_check(self, check_id: object) -> None:
        if not isinstance(check_id, str) or check_id not in ALLOWED_CHECKS:
            return
        with self._lock:
            gen = self._check_gen.get(check_id, 0)
            self._check_stops[check_id] = True
            proc = self._check_procs.get(check_id)
        if proc is not None:
            terminate_process(proc)
        with self._lock:
            if self._check_gen.get(check_id, 0) != gen:
                return
            if self._check_procs.get(check_id) is proc:
                self._check_procs.pop(check_id, None)
            entry = self._checks.get(check_id)
            if entry is not None and entry["status"] == "running":
                entry["status"] = "stopped"
        self.publish()

    # -- Screenshots --------------------------------------------------------

    def _start_screenshot(self, cwd_raw: object, mode: object, component_raw: object) -> None:
        cwd, err = validate_checkout(cwd_raw)
        if err or cwd is None:
            self._set_error(err)
            return
        if not isinstance(mode, str) or mode not in ALLOWED_SHOT_MODES:
            self._set_error(f"Unsupported screenshot mode: {mode!r}")
            return
        component: str | None = None
        if mode == "component":
            component, comp_err = validate_component_name(component_raw)
            if comp_err:
                self._set_error(comp_err)
                return
        just_bin = find_tool("just", "SIMPLE_DEV_JUST_BIN")
        if not just_bin:
            self._set_error("`just` was not found in PATH.")
            return

        with self._lock:
            if self._shot_proc is not None and self._shot_proc.poll() is None:
                return
            self._shot_stop = False
            self._error = None
            dev_pid = (
                self._dev.get("pid")
                if self._dev is not None and self._dev.get("status") == "running" and self._dev.get("cwd") == cwd
                else None
            )
            self._shot = {
                "status": "running",
                "mode": mode,
                "component": component,
                "cwd": cwd,
                "path": None,
                "preview": None,
                "duration_ms": None,
                "output": "",
                "error": None,
            }
        self.publish()

        threading.Thread(
            target=self._run_shot_worker,
            args=(cwd, mode, component, dev_pid, just_bin),
            daemon=True,
        ).start()

    def _run_shot_worker(
        self,
        cwd: str,
        mode: str,
        component: str | None,
        dev_pid: int | None,
        just_bin: str,
    ) -> None:
        started = time.monotonic()
        env = tool_env()
        if mode == "window":
            out_rel = "target/screenshot.png"
            argv = [just_bin, "screenshot", out_rel]
            if dev_pid is not None:
                argv.append(str(dev_pid))
        else:
            assert component is not None
            out_rel = f"target/components/{component}.png"
            argv = [just_bin, "component-shot", component, out_rel, "apps/simple"]

        abs_out = os.path.join(cwd, out_rel)

        def append(chunk: str, publish: bool = True) -> None:
            with self._lock:
                if self._shot is None:
                    return
                self._shot["output"] = append_bounded(self._shot["output"], chunk)
            if publish:
                self.publish()

        rc = 1
        try:
            proc = self._spawn(argv, cwd, env)
            with self._lock:
                if self._shot_stop or self._shutdown:
                    terminate_process(proc)
                    return
                self._shot_proc = proc
            rc = self._stream_proc(proc, append)
        except OSError as error:
            append(f"{error}\n", publish=False)

        elapsed = int((time.monotonic() - started) * 1000)
        preview: str | None = None
        if rc == 0 and os.path.isfile(abs_out):
            with self._lock:
                self._shot_seq += 1
                seq = self._shot_seq
            preview = stage_image_preview(abs_out, seq)

        with self._lock:
            self._shot_proc = None
            if self._shot is not None:
                self._shot["duration_ms"] = elapsed
                if rc == 0 and os.path.isfile(abs_out):
                    self._shot["status"] = "done"
                    self._shot["path"] = abs_out
                    self._shot["preview"] = preview
                    self._shot["error"] = None
                else:
                    self._shot["status"] = "failed"
                    self._shot["path"] = None
                    self._shot["preview"] = None
                    self._shot["error"] = last_non_empty_line(
                        self._shot["output"],
                        f"Screenshot command exited with {rc}",
                    )
        self.publish()

    # -- Cleanup ------------------------------------------------------------

    def shutdown(self) -> None:
        with self._lock:
            self._shutdown = True
            self._dev_stop = True
            self._shot_stop = True
            for key in list(self._check_procs):
                self._check_stops[key] = True
            procs: list[subprocess.Popen[str]] = []
            if self._dev_proc is not None:
                procs.append(self._dev_proc)
            procs.extend(self._check_procs.values())
            if self._shot_proc is not None:
                procs.append(self._shot_proc)
        for proc in procs:
            terminate_process(proc)


def emit_json(state: dict) -> None:
    print(json.dumps(state, separators=(",", ":")), flush=True)


def main() -> None:
    engine = Engine(emit_json)
    atexit.register(engine.shutdown)

    def handle_signal(_signum, _frame) -> None:
        engine.shutdown()
        raise SystemExit(0)

    signal.signal(signal.SIGTERM, handle_signal)
    signal.signal(signal.SIGINT, handle_signal)

    engine.publish()
    for line in sys.stdin:
        text = line.strip()
        if not text:
            continue
        try:
            envelope = json.loads(text)
        except ValueError:
            print(f"simple-dev: ignoring malformed line: {text!r}", file=sys.stderr, flush=True)
            continue
        try:
            engine.handle_envelope(envelope)
        except Exception as error:
            print(f"simple-dev: unhandled error: {error}", file=sys.stderr, flush=True)
            engine._set_error(str(error)[:240])
    engine.shutdown()


if __name__ == "__main__":
    main()
