"""Run only in a private folder of the reserved guest. Never export process logs."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time


def front():
    return int(subprocess.check_output(["./probe", "0"]))


def run(engine, original, mode):
    if front() != original:
        raise RuntimeError("guest focus changed")
    record = {"engine": engine, "mode": mode, "source": []}
    with tempfile.TemporaryDirectory() as temp, tempfile.TemporaryFile() as errors:
        env = dict(HOME=temp, TMPDIR=temp, XDG_CACHE_HOME=temp, XDG_STATE_HOME=temp,
                   XDG_CONFIG_HOME=temp, PATH="/usr/bin:/bin", RUST_LOG="error")
        if mode in ("mark", "control"):
            env.update(RELAY_GUEST_TEST="1", RELAY_FINISH_MARK="1")
        with subprocess.Popen([str(Path.cwd() / (engine + "-parallel")), "--no-user"], cwd="fixture", env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=errors) as app:
            try:
                time.sleep(4)
                if app.poll() is None:
                    source, = Path(temp).glob("*/components/message-line.luau")
                    with tempfile.TemporaryFile() as output, subprocess.Popen(["./probe", str(app.pid)], env=dict(os.environ, MODE=mode),
                                          stdout=output) as probe:
                        deadline = time.monotonic() + 60
                        while probe.poll() is None:
                            if time.monotonic() > deadline:
                                probe.kill()
                                raise TimeoutError("probe")
                            if source.exists():
                                digest = hashlib.sha256(source.read_bytes()).hexdigest()
                                changes = record["source"]
                                if not changes or changes[-1]["sha256"] != digest:
                                    changes.append(dict(us=time.time_ns() // 1000, sha256=digest))
                            time.sleep(0.02)
                        output.seek(0)
                        record.update(code=probe.returncode, events=json.loads(output.read() or b"[]"))
                record["alive"] = app.poll() is None
            finally:
                if app.poll() is None:
                    app.terminate()
                    app.wait(timeout=5)
                errors.seek(0)
                record["marks"] = [s for s in errors.read().decode(errors="replace").splitlines()
                                   if re.fullmatch(r"RELAY_MARK (missing-client|[-0-9 ]+)", s)]
                time.sleep(1)
                record["restored"] = front() == original
                print(json.dumps(record, separators=(",", ":"), ensure_ascii=False), flush=True)
    if not record["restored"]:
        raise RuntimeError("guest focus changed")


if __name__ == "__main__":
    if not subprocess.check_output(["sysctl", "-n", "hw.model"]).startswith(b"VirtualMac"):
        raise SystemExit(2)
    if sys.argv[1:] not in (["keys"], ["mark"], ["control"]):
        raise SystemExit("choose keys, mark or control")
    # An app/ beside the executable overrides the temporary project as a bundle.
    Path("fixture").mkdir(exist_ok=True)
    if Path("app").exists():
        Path("app").rename("fixture/app")
    initial = front()
    for renderer in ("gpui", "rune"):
        run(renderer, initial, sys.argv[1])
