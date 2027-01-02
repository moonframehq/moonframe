"""Offline tests for Simple's Windows chat package, runnable on Linux too."""

import hashlib
import io
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/release"))
import check_windows_chat as chat  # noqa: E402


class Package(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.bundle = self.root / "Simple"
        provider = self.bundle / "bundle/app/providers/chat/provider.toml"
        provider.parent.mkdir(parents=True)
        provider.touch()
        self.redist = self.root / "Visual Studio"
        self.crt = self.redist / "x64/Microsoft.VC143.CRT"
        self.crt.mkdir(parents=True)
        env = patch.dict(os.environ, VCToolsRedistDir=str(self.redist))
        env.start()
        self.addCleanup(env.stop)

    def test_requires_helper_and_complete_runtime_before_probe(self):
        with patch.object(chat, "probe") as probe:
            with self.assertRaisesRegex(ValueError, "sheprd-acp.exe"):
                chat.package(self.bundle)
            helper = self.bundle / "sheprd-acp.exe"
            helper.touch()
            for name in chat.RUNTIME:
                with self.assertRaisesRegex(ValueError, "VCToolsRedistDir"):
                    chat.package(self.bundle)
                (self.crt / name).write_text(name)
            probe.assert_not_called()
            (self.crt / "other.dll").touch()
            chat.package(self.bundle)
            self.assertEqual(probe.call_args.args[0], helper.resolve())
            self.assertFalse(probe.call_args.args[1].exists())
            self.assertFalse((self.bundle / "other.dll").exists())
            for name in chat.RUNTIME:
                self.assertEqual((self.bundle / name).read_text(), name)

    def test_reconnect_requires_the_saved_reply(self):
        class Relay:
            stdin = io.BytesIO()
            stdout = io.BytesIO()

        for reply in ("ping", "pong"):
            relay = Relay()
            relay.stdout = io.BytesIO()
            chat.send(relay.stdout, {"type": "welcome", "version": 1})
            chat.send(relay.stdout, {"type": "snapshot", "transcript": {
                "entries": [{"kind": {"type": "agent", "text": reply}}]}})
            relay.stdout.seek(0)
            if reply == "ping":
                with self.assertRaisesRegex(ValueError, "lost the reply"):
                    chat.exchange(relay, True)
            else:
                chat.exchange(relay, True)

    @unittest.skipUnless(os.name == "posix", "simulates Git Bash on a Unix host")
    def test_windows_archive_hash_and_member(self):
        script = (ROOT / "scripts/release/sheprd-acp.sh").read_text()
        release = re.search(r"^RELEASE=(.+)$", script, re.M)[1]
        archive = self.root / "source.zip"
        with zipfile.ZipFile(archive, "w") as z:
            z.writestr(f"Sheprd-{release}-x86_64-pc-windows-msvc/sheprd-acp.exe", b"chat")
            z.writestr("other.exe", b"unrelated")
        out = self.root / "helper files"

        def extract(source):
            prefix = """
uname() { if [[ $1 == -m ]]; then echo x86_64; else echo MINGW64_NT; fi; }
curl() { while [[ $1 != --output ]]; do shift; done; cp "$SOURCE" "$2"; }
"""
            return subprocess.run(["bash", "-c", prefix + source, "fetch", out],
                                  env=dict(os.environ, SOURCE=str(archive), TMPDIR=str(self.root)),
                                  text=True, capture_output=True)

        rejected = extract(script)
        self.assertNotEqual(rejected.returncode, 0)
        self.assertIn("SHA-256", rejected.stderr)
        self.assertFalse(list(out.iterdir()))
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        accepted = extract(re.sub(r"^WINDOWS_SHA256=.+$", f"WINDOWS_SHA256={digest}", script, flags=re.M))
        self.assertEqual(accepted.returncode, 0, accepted.stderr)
        self.assertEqual([f.name for f in out.iterdir()], ["sheprd-acp.exe"])
        self.assertEqual(Path(accepted.stdout.strip()).read_bytes(), b"chat")

    @unittest.skipUnless(os.name == "posix", "simulates Git Bash on a Unix host")
    def test_staged_bundle_uses_exe_and_refuses_incomplete_dist(self):
        paths = self.root / "paths"
        paths.write_text(f"name\tsimple\ntitle\tSimple\napp\t{self.root}\n")
        helper = self.root / "fixture.exe"
        helper.write_bytes(b"chat")
        helper.chmod(0o755)
        out = self.root / "out"
        script = """
uname() { echo MINGW64_NT; }
cygpath() { echo "$2"; }
export -f uname cygpath
scripts/bundle-app.sh "$1" simple
"""
        env = dict(os.environ, MOONFRAME_BINARY="/bin/true", MOONFRAME_BUNDLE_PATHS=str(paths),
                   MOONFRAME_STAGED_RESOURCES=str(self.bundle), SHEPRD_ACP=str(helper), DIST="")

        def bundle(**changes):
            return subprocess.run(["bash", "-c", script, "build", out], cwd=ROOT,
                                  env=dict(env, **changes), text=True, capture_output=True)

        staged = bundle()
        self.assertEqual(staged.returncode, 0, staged.stderr)
        self.assertEqual((out / "Simple/sheprd-acp.exe").read_bytes(), b"chat")
        missing = bundle(DIST=str(self.root / "dist"), SHEPRD_ACP="")
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("requires SHEPRD_ACP", missing.stderr)
        self.assertFalse((self.root / "dist").exists())
        required = bundle(MOONFRAME_REQUIRE_LUMEN="1")
        self.assertNotEqual(required.returncode, 0)
        self.assertIn("does not include Lumen", required.stderr)
