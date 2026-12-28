"""Drive the Memory Usage plugin's provider, against a fake ps and the real one."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

PROVIDER = Path(__file__).resolve().parents[1] / "examples/plugins/memory-usage/providers/footprint/footprint.sh"
MB = 1024


class FootprintProviderTest(unittest.TestCase):
    def run_provider(self, processes=None, pids=(), messages=()):
        """What it publishes with this test as the app; `processes` are ps's rows."""
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            saved = home / "moonframe/chat/simple.json"
            saved.parent.mkdir(parents=True)
            chats = [{"id": str(pid), "pid": pid, "session": None} for pid in pids]
            saved.write_text(json.dumps({"chats": chats, "warm": {"pid": None}}, separators=(",", ":")))
            path = os.environ["PATH"]
            if processes is not None:
                (home / "rows").write_text("".join(f"{' '.join(map(str, row))}\n" for row in processes))
                fake = home / "ps"
                fake.write_text(f'#!/bin/sh\ncat "{home}/rows"\n')
                fake.chmod(0o755)
                path = f"{home}:{path}"
            stdin = "".join(json.dumps({"from": "memory-usage", "message": m}, separators=(",", ":")) + "\n" for m in messages)
            result = subprocess.run(
                ["bash", str(PROVIDER)], input=stdin, capture_output=True, text=True, timeout=20,
                env={**os.environ, "PATH": path, "XDG_STATE_HOME": folder, "MOONFRAME_PROFILE": "simple"},
            )
            self.assertEqual((result.returncode, result.stderr), (0, ""))
            return [json.loads(line) for line in result.stdout.splitlines()]

    def test_adds_up_the_app_its_helpers_and_each_chat(self):
        app = os.getpid()
        published = self.run_provider([
            (app, 1, 300 * MB, "/opt/moonframe --profile simple"),
            (900001, app, 10 * MB, "bash machines.sh"),
            (900002, 900001, 14 * MB, "sheprd machine list"),
            # Started by this run of the app, and by one before it.
            (900010, app, 5 * MB, "/usr/bin/sheprd-acp --headless --cwd /home/a\\work b/\"w\" --choose claude"),
            (900011, 900010, 200 * MB, "claude -p"),
            (900012, 900011, 50 * MB, "node server.js --headless --cwd /elsewhere"),
            (900020, 1, 6 * MB, "/usr/bin/sheprd-acp --headless --cwd /w/2 -- old --mcp-server {} --load abc claude"),
            # Another app's chat, and a number since given to another program.
            (900030, 1, 900 * MB, "/usr/bin/sheprd-acp --headless --cwd /w/3 --choose claude"),
            (900040, 1, 900 * MB, "/usr/bin/firefox"),
        ], pids=(900010, 900020, 900040, 900050))
        self.assertEqual(published, [{
            "available": True, "watching": False, "total": 585, "app": 300, "helpers": 24, "helper_count": 2,
            "chats": [
                {"cwd": '/home/a\\work b/"w"', "memory": 255, "processes": 3},
                {"cwd": "/w/2 -- old", "memory": 6, "processes": 1},
            ],
        }])

    def test_leaves_itself_out(self):
        published = self.run_provider(messages=("watch", "rest"))
        self.assertTrue(published[0]["available"])
        self.assertEqual([one["watching"] for one in published], [False, True, False])
        self.assertGreater(published[0]["app"], 0)
        for one in published:
            self.assertEqual((one["helper_count"], one["helpers"], one["chats"]), (0, 0, []))

    def test_says_when_it_cannot_tell(self):
        published = self.run_provider([])
        self.assertEqual([one["available"] for one in published], [False])
        self.assertEqual(published[0]["chats"], [])


if __name__ == "__main__":
    unittest.main()
