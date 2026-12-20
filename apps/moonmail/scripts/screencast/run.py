#!/usr/bin/env python3
"""Moonmail screencast runner wrapping feature-screencast/scripts/screencast.py.

Adapts three Moonmail-specific details without duplicating the pipeline:
1. Wipes ~/moonmail-demo and ~/.local/state/moonmail-demo before launch so
   every take starts from a spotless Demo archive and default layout.
2. Uses Cmd-M (Window > Minimize) for the sync mark because Moonmail binds
   Minimize rather than Hide (Cmd-H).
3. Uses a 22 s tail and fast guest HTTP transfer (SHA-256 verified) so
   screencapture's SIGINT flush never clips the final segment.
"""

import hashlib
import os
import subprocess
import sys
import time
from pathlib import Path

SKILL_SCRIPTS = Path(
    os.environ.get(
        "FEATURE_SCREENCAST_SCRIPTS",
        str(Path.home() / ".agents/skills/feature-screencast/scripts"),
    )
)
if not (SKILL_SCRIPTS / "screencast.py").is_file():
    raise SystemExit(
        f"Missing screencast.py in {SKILL_SCRIPTS}. "
        "Install the feature-screencast skill or set FEATURE_SCREENCAST_SCRIPTS."
    )
sys.path.insert(0, str(SKILL_SCRIPTS))
import screencast  # noqa: E402

screencast.TAIL = 22.0

_orig_machine = screencast.machine
_orig_launch = screencast.launch
_orig_pull = screencast.pull


def _machine(name, *args):
    # Moonmail binds Cmd-M (Minimize) rather than Cmd-H (Hide) for the sync mark.
    if args == ("key", "cmd+h"):
        args = ("key", "cmd+m")
    return _orig_machine(name, *args)


def _launch(name, variant, work):
    # Quit any running instance and restore only the isolated demo directories.
    screencast.sh(
        name,
        "pkill -x moonmail 2>/dev/null || true; sleep 0.8; "
        "rm -rf ~/moonmail-demo ~/.local/state/moonmail-demo ~/.config/moonmail-demo "
        "/tmp/moonmail-demo-draft-id /tmp/send-draft.out; "
        "if [ -d ~/moonmail-fixture-base ]; then cp -R ~/moonmail-fixture-base ~/moonmail-demo; fi",
    )
    return _orig_launch(name, variant, work)


def _guest_ip(name):
    out = screencast.sh(name, "ipconfig getifaddr en0 2>/dev/null || true").strip()
    return out or None


def _pull(name, remote, local):
    ip = _guest_ip(name)
    if not ip:
        return _orig_pull(name, remote, local)
    port = 18996
    server = (
        "import http.server, socketserver, sys\n"
        "path = sys.argv[1]\n"
        "class H(http.server.BaseHTTPRequestHandler):\n"
        "    def do_GET(self):\n"
        "        with open(path, 'rb') as f: data = f.read()\n"
        "        self.send_response(200)\n"
        "        self.send_header('Content-Length', str(len(data)))\n"
        "        self.end_headers()\n"
        "        self.wfile.write(data)\n"
        "    def log_message(self, *a): pass\n"
        "socketserver.TCPServer.allow_reuse_address = True\n"
        f"with socketserver.TCPServer(('0.0.0.0', {port}), H) as s: s.handle_request()\n"
    )
    try:
        screencast.sh(name, 'nohup python3 -c "$1" "$2" >/dev/null 2>&1 &', server, remote)
        time.sleep(0.8)
        subprocess.run(
            ["curl", "-fsS", "--max-time", "60", "-o", str(local), f"http://{ip}:{port}/"],
            check=True,
        )
        remote_sum = screencast.sh(name, 'shasum -a 256 "$1"', remote).split()[0]
        local_sum = hashlib.sha256(Path(local).read_bytes()).hexdigest()
        if remote_sum != local_sum:
            raise RuntimeError("SHA-256 mismatch after HTTP pull")
    except Exception as exc:
        print(f"fast pull failed ({exc}); falling back to exec pull", file=sys.stderr)
        return _orig_pull(name, remote, local)


screencast.machine = _machine
screencast.launch = _launch
screencast.pull = _pull

if __name__ == "__main__":
    screencast.main()
