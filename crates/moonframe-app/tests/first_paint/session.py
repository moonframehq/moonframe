"""Disposable app, private display and private session bus for each run."""
import contextlib
import ctypes
import json
import os
from pathlib import Path
import secrets
import shutil
import signal
import struct
import select
import subprocess as sp
import sys
import tempfile
import time

from fixture import Provider
from frames import Frames, HEIGHT, WIDTH, HERE

def authority(target):
    def field(s):
        return struct.pack(">H", len(s)) + s
    # FamilyWild plus an empty display number matches only this private cookie.
    target.write_bytes(b"\xff\xff" + field(b"") + field(b"") + field(b"MIT-MAGIC-COOKIE-1") + field(secrets.token_bytes(16)))
    target.chmod(0o600)


class Session:
    def __init__(self, app, out, root, helper, binaries, transport, *, bundle=False):
        self.app = app
        self.out = out
        self.mf = root.resolve()
        self.bin = binaries.resolve()
        self.acp = helper.resolve(strict=True)
        self.bundle = bundle
        if bundle:
            resources = self.mf / "share/moonframe-simple"
            if app != "simple" or self.bin != self.mf / "bin":
                raise RuntimeError("Expected a standalone Simple prefix")
            if not (resources / "bundle/app/moonframe.toml").is_file():
                raise RuntimeError("Missing bundled Simple app")
        else:
            resources = self.bin
        if not self.acp.samefile(resources / "sheprd-acp"):
            raise RuntimeError("Setup and GUI must use the same helper")
        if not bundle and not (self.mf / "apps/simple/moonframe.toml").is_file():
            raise RuntimeError("MF must point to the Moonframe checkout")
        if app == "simple":
            simple = resources / "bundle/app" if bundle else self.mf / "apps/simple"
            if not (simple / "mods/settings-models/main.luau").is_file():
                raise RuntimeError("Simple needs the Lumen integration from Moonframe #974 (Models page missing)")
            if not bundle:
                check = self.mf / "scripts/release/check_moltis.py"
                if not check.is_file():
                    raise RuntimeError("Set MF to a checkout with Moonframe #974 (Lumen pin check missing)")
                sp.run([sys.executable, "-B", check, "--pins"], check=True)
        # PR_SET_CHILD_SUBREAPER lets cleanup find only this run's own workers.
        if ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) != 0:
            raise RuntimeError('subreaper')
        self.out.mkdir(parents=True, exist_ok=False)
        parent = Path(os.environ.get("PAINT_DIR", HERE)).resolve()
        if len(os.fsencode(parent)) > 38:
            raise RuntimeError("Use a shorter PAINT_DIR for AF_UNIX chat sockets")
        self.processes = []
        self.frames = None
        self.xtools = Path(os.environ.get("XTOOLS", "/usr"))
        # The driver can only call close() once construction has succeeded.
        with contextlib.ExitStack() as cleanup:
            self.home = Path(cleanup.enter_context(tempfile.TemporaryDirectory(dir=parent, prefix="h")))
            self.log = cleanup.enter_context((out / "app.log").open("wb"))
            self.server = cleanup.enter_context(contextlib.closing(Provider(transport)))
            self.prepare_home()
            self.guard = [str(HERE / "isolate"), str(self.home), str(self.mf), str(self.bin),
                          str(self.acp), str(self.server.server_port)]
            self.cleanup = cleanup.pop_all()

    def prepare_home(self):
        self.env = dict(HOME=str(self.home), PATH=f"{self.home}/bin:/usr/bin:/bin",
                      LANG="C.UTF-8", TERM="xterm-256color", SHELL="/bin/sh",
                      XDG_SESSION_TYPE="x11", VK_DRIVER_FILES="/usr/share/vulkan/icd.d/lvp_icd.json",
                      LP_NUM_THREADS="4", GIT_CONFIG_NOSYSTEM="1", TMPDIR=str(self.home),
                      SHEPRD_PROVIDER_PROFILE=self.app, HC_SESSION="paint")
        for name, relative in {"XDG_CONFIG_HOME": "c", "XDG_STATE_HOME": "s", "XDG_DATA_HOME": "d",
                  "XDG_CACHE_HOME": "k", "XDG_RUNTIME_DIR": "r", "HERDR_CONFIG_PATH": "config.toml",
                  "HERDR_SOCKET_PATH": "a.sock", "HERDR_CLIENT_SOCKET_PATH": "a-client.sock",
                  "XAUTHORITY": "auth", "HC_SOCKET": "core.sock", "MOONFRAME_FRAME_LOG": "frames.jsonl"}.items():
            self.env[name] = str(self.home / relative)
        for name in ("c", "s", "d", "k", "r", "bin", "work"):
            (self.home / name).mkdir(mode=0o700)
        if self.bundle:
            # An installed helper must not mask a broken bundle lookup.
            for name in ("sheprd-acp", "herdr-acp"):
                stub = self.home / "bin" / name
                stub.write_text('#!/bin/sh\necho "Unexpected PATH helper: $0" >&2\nexit 1\n')
                stub.chmod(0o700)
        else:
            (self.home / "bin/sheprd-acp").symlink_to(self.acp)
        (self.home / "config.toml").write_text('onboarding = false\n[ui]\nprompt_new_tab_name = false\n[terminal]\ndefault_shell = "/bin/sh"\nshell_mode = "non_login"\n')
        (self.home / "fixture.txt").write_text("synthetic read result\n")
        (self.home / "work/fixture.txt").write_text("synthetic read result\n")

    def launch(self, args, env=None, **kwargs):
        p = sp.Popen(args, env=env or self.env, cwd=self.home / "work", start_new_session=True,
                   stdin=sp.DEVNULL, stdout=kwargs.pop('stdout', self.log), stderr=self.log, **kwargs)
        self.processes.append(p)
        return p

    def command(self, args, check=True, **kwargs):
        r = sp.run(self.guard + list(map(str, args)), cwd=self.home / "work", env=self.env,
                 capture_output=True, timeout=20, **kwargs)
        if r.returncode and check:
            raise RuntimeError((args[0], r.returncode, (r.stderr or r.stdout).decode(errors="replace")[-800:]))
        return r.stdout.decode(errors='replace')

    def verify_bundle_worker(self):
        # Inspect only descendants of this test, including reparented
        # helpers. The first HTTP request is held open during this check.
        pending = [Path("/proc/self")]
        seen = set()
        while pending:
            parent = pending.pop()
            for children in (parent / "task").glob("*/children"):
                try:
                    pids = children.read_text().split()
                except (FileNotFoundError, ProcessLookupError):
                    continue
                for pid in pids:
                    if pid in seen:
                        continue
                    seen.add(pid)
                    child = Path("/proc") / pid
                    pending.append(child)
                    try:
                        if not (child / "exe").samefile(self.acp):
                            continue
                        if b"moltis-worker" in (child / "cmdline").read_bytes().split(b"\0")[1:]:
                            print("Verified Lumen worker from the Simple bundle", flush=True)
                            return
                    except (FileNotFoundError, ProcessLookupError):
                        continue
        raise RuntimeError("The packaged helper is not serving the chat")

    def x(self, *args, check=True):
        ev = dict(self.env, LD_LIBRARY_PATH=str(self.xtools / "lib/x86_64-linux-gnu"))
        r = sp.run([self.xtools / "bin/xdotool", *map(str, args)], env=ev, capture_output=True,
                 check=check, timeout=15, cwd=self.home)
        return r.stdout.decode().strip()

    def desktop(self):
        authority(self.home / "auth")
        r, w = os.pipe()
        try:
            server = self.launch([self.xtools / "bin/Xvfb", "-displayfd", str(w), "-screen", "0", f"{WIDTH}x{HEIGHT}x24",
                           "-nolisten", "tcp", "-auth", self.home / "auth", "-noreset"], pass_fds=(w,))
        finally: os.close(w)
        with os.fdopen(r) as fd:
            display = int(fd.readline())
        self.env['DISPLAY'] = f":{display}"
        (self.home / "bus.conf").write_text(f'<busconfig><type>session</type><listen>unix:path={self.home}/bus</listen><policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>')
        bus = self.launch(["/usr/bin/dbus-daemon", f"--config-file={self.home}/bus.conf", "--nofork", "--print-address=1"], stdout=sp.PIPE)
        if bus.stdout is None:
            raise RuntimeError("Missing private D-Bus address pipe")
        with bus.stdout as address:
            self.env["DBUS_SESSION_BUS_ADDRESS"] = address.readline().decode().strip()
        if not self.env["DBUS_SESSION_BUS_ADDRESS"] or server.poll() is not None:
            raise RuntimeError("Private X11 or D-Bus failed")
        os.environ["XAUTHORITY"] = self.env["XAUTHORITY"]
        self.frames = Frames(self.env)
        self.x("mousemove", 5, 5)

    def manage(self, **fields):
        body = {"version": 1, "profile": self.app, **fields}
        with sp.Popen(self.guard + [self.acp, "providers", "--json"], cwd=self.home / "work", env=self.env,
                      stdin=sp.PIPE, stdout=sp.PIPE, stderr=self.log) as setup:
            # Closing stdin is the cancellation signal for providers --json.
            # Leave it open until a terminal result, with a bounded wait.
            try:
                if setup.stdin is None or setup.stdout is None:
                    raise RuntimeError("Missing provider setup pipes")
                setup.stdin.write((json.dumps(body) + "\n").encode())
                setup.stdin.flush()
                deadline = time.monotonic() + 15
                buf = b""
                while True:
                    if not select.select([setup.stdout], [], [], max(0, deadline - time.monotonic()))[0]:
                        raise TimeoutError("provider setup")
                    data = os.read(setup.stdout.fileno(), 65536)
                    if not data:
                        raise RuntimeError("helper EOF during provider setup")
                    buf += data
                    events = buf.split(b"\n")
                    buf = events.pop()
                    results = [j for j in map(json.loads, events) if j["event"] != "progress"]
                    if results:
                        snapshot = results[-1]
                        break
                setup.wait(timeout=5)
            finally:
                if setup.poll() is None:
                    setup.kill()
        if snapshot.get("event") != "result" or not snapshot["snapshot"].get("default_choice"):
            raise RuntimeError(f"synthetic setup failed: {snapshot.get('code')}")
        return snapshot["snapshot"]

    def setup(self):
        agents = json.loads(self.command([self.acp, "agents", "--json"]))
        if not any(a["agent"] in ("lumen", "moltis") for a in agents["agents"]):
            raise RuntimeError("Expected a matching sheprd-acp with Lumen enabled (Sheprd #2981)")
        snapshot = self.manage(op="save", revision=0,
                               draft=dict(kind="custom", alias="Paint fixture", endpoint=self.server.url))
        if self.server.transport == "websocket":
            self.manage(op="tune", revision=snapshot["revision"], choice=snapshot["default_choice"],
                        tuning=dict(wire_api="responses", stream_transport="websocket"))

    def start(self):
        self.setup()
        self.desktop()
        if self.bundle:
            args = [self.bin / "moonframe-simple"]
        elif self.app == "simple":
            program = self.bin / "moonframe"
            self.command([program, "app", "link", self.mf / "apps/simple", "--yes"])
            args = [program, "--profile", "simple"]
        else:
            args = [self.bin / "sheprd"]
        layer = self.home / "layer"
        layer.mkdir()
        shutil.copy(HERE / "present.so", layer / "present.so")
        manifest = {"file_format_version": "1.1.2", "layer": {"name": "VK_LAYER_TEST_present",
                  "type": "GLOBAL", "library_path": "./present.so", "api_version": "1.3.0",
                  "implementation_version": "1", "description": "Private present timing"}}
        (layer / "present.json").write_text(json.dumps(manifest))
        gui_env = dict(self.env, VK_LAYER_PATH=str(layer), VK_INSTANCE_LAYERS="VK_LAYER_TEST_present",
                     PAINT_PRESENT_LOG=str(self.home / "presents"))
        # Only the setup probe gets a profile override. The app has to
        # select its own profile when launching chat and inventory helpers.
        gui_env.pop("SHEPRD_PROVIDER_PROFILE", None)
        self.gui = self.launch(self.guard + args, env=gui_env)
        end = time.monotonic() + 30
        while time.monotonic() < end:
            if self.gui.poll() is not None: raise RuntimeError(f"GUI exit {self.gui.returncode}")
            candidates = self.x("search", "--onlyvisible", "--pid", self.gui.pid, check=False).splitlines()
            if candidates:
                self.window = candidates[-1]
                self.x("windowfocus", self.window)
                time.sleep(1)
                return
            time.sleep(0.1)
        raise RuntimeError("no native window")

    def save(self, name):
        if self.frames is None:
            raise RuntimeError("No display available for screenshot")
        self.frames.grab()[2].save(self.out / f"{name}.png")

    def close(self):
        primary = sys.exc_info()[1]
        try:
            with self.cleanup as cleanup:
                for name in ("presents", "frames.jsonl"):
                    cleanup.callback(self.copy_evidence, name)
                cleanup.callback(self.stop_processes)
                if self.frames:
                    cleanup.callback(self.frames.close)
                    if self.frames.ring:
                        self.save("last")
        except Exception as error:
            if primary is None:
                raise
            print(f"Cleanup also failed: {error}", file=sys.stderr)

    def copy_evidence(self, name):
        if (self.home / name).exists():
            shutil.copy(self.home / name, self.out / name)

    def stop_processes(self):
        # A Linux child subreaper adopts detached workers on parent exit.
        # Only consider this driver's own descendants, never other apps.
        for p in reversed(self.processes):
            if p.poll() is None:
                with contextlib.suppress(ProcessLookupError): os.killpg(p.pid, signal.SIGTERM)
        for p in self.processes:
            with contextlib.suppress(sp.TimeoutExpired): p.wait(timeout=1)
        for _ in range(10):
            children = [int(n) for f in Path("/proc/self/task").glob("*/children") for n in f.read_text().split()]
            if not children: break
            for pid in children:
                with contextlib.suppress(ProcessLookupError, ChildProcessError):
                    if os.waitpid(pid, os.WNOHANG)[0] == 0:
                        os.kill(pid, signal.SIGKILL)
            time.sleep(.05)
