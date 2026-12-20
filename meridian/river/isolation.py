"""Crash only the nested WM's own Studio child. Keep typing in the same foot."""
import os
import re
import signal
import subprocess
import time
from pathlib import Path

from smoke import require, wait_for


def exercise(nested, logs, root, start, finish, read, terminal, send, capture, processes):
    def event(marker):
        return wait_for(marker, lambda: marker in read("wm"), processes)

    def child(label):
        match = wait_for(label, lambda: re.search(
            rf"^studio {label} pid=(\d+) ", read("wm"), re.MULTILINE), processes)
        pid = int(match[1])
        require(os.getpgid(pid) == processes["wm"].pid, "unexpected process group")
        return pid

    def status(pid):
        return Path(f"/proc/{pid}/status").read_text()

    def verify_parent(pid):
        parent = processes["wm"].pid
        require(re.search(rf"^PPid:\s+{parent}$", status(pid), re.MULTILINE),
                "unexpected Studio parent")

    blue, green, purple = (32, 64, 128), (32, 112, 80), (105, 67, 136)
    # This unrelated client deliberately claims the trusted manifest's ID.
    terminal("Artwork", "204080", app_id="studio")
    event("map id=1 ")
    event("map id=2 ")
    event("preview=ack pending=approved")
    first = child("active")
    require('.set_app_id("studio")' in read("Artwork"), "missing app_id collision")
    send("Artwork", "before")
    capture("approved", [blue, green])

    driver = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve() / "pointer"
    start("pointer", [driver], nested, subprocess.PIPE)

    def click(x):
        pipe = processes["pointer"].stdin
        for action in (f"{x} 200 0 0", "0 0 272 1", "0 0 272 0"):
            pipe.write((action + "\n").encode())
            pipe.flush()
            time.sleep(0.06)

    # Pin the child before signaling it. Never use River's unreliable_pid or
    # a name search to target processes. The harness owns this process group.
    handle = os.pidfd_open(first)
    try:
        verify_parent(first)
        signal.pidfd_send_signal(handle, signal.SIGSTOP)
        try:
            wait_for("Studio suspended", lambda: "State:\tT" in status(first), processes)
            # A focused client can receive keys even if a WM is stuck. Check
            # a new River manage/render sequence while the provider is frozen.
            offset = len(read("wm"))
            click(300)
            wait_for("WM responds during suspension", lambda: re.search(
                r"\.window_interaction,.*focus id=1.*render_finish windows=2",
                read("wm")[offset:], re.DOTALL), processes)
            send("Artwork", "during")
            require("State:\tT" in status(first), "Studio resumed during input")
            capture("blocked", [blue, green])
        finally:
            signal.pidfd_send_signal(handle, signal.SIGKILL)
    finally:
        os.close(handle)

    event("closed id=2 mapped=true")
    event("pending=revoked target=stale")
    second = child("replacement")
    verify_parent(second)
    require(first != second and not Path(f"/proc/{first}").exists(), "old child still present")
    event("old=stale fresh=denied")
    event("map id=3 ")
    send("Artwork", "after")
    capture("restarted", [blue, purple])
    trace = read("wm")
    require(set(re.findall(r"^focus id=(\d+)", trace, re.MULTILINE)) == {"1"}
            and "focus cleared" not in trace.split("map id=1 ", 1)[1], "focus stolen")
    require("closed id=1" not in trace, "Artwork was replaced")
    print(f"Studio {first} killed and reaped, replacement {second} denied replay, "
          "Artwork kept focus", flush=True)

    # A real click and key must work in the new process too. q closes it.
    click(900)
    event("focus id=3")
    # Allow River to attach the new virtual keyboard and send its keymap
    # before pressing q, just as for terminal input in smoke.py.
    subprocess.run(["wtype", "-s", "150", "-k", "q", "-s", "100"],
                   env=nested, check=True, timeout=3)
    event("closed id=3 mapped=true")
    event("studio stopped")
    send("Artwork", "restored")
    capture("survivor", [blue, blue])
    send("Artwork", "quit")
    finish("Artwork")
    finish("wm")
    lines = (root / "Artwork.input").read_text()
    (logs / "Artwork.input").write_text(lines)
    require(lines.splitlines() == ["before", "during", "after", "restored", "quit"],
            f"unexpected input {lines!r}")
    require(not Path(f"/proc/{second}").exists(), "replacement survived cleanup")
    for line in read("wm").splitlines():
        if line.startswith("studio "):
            print(line)
