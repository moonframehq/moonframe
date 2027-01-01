"""Release checks for Simple's optional built-in harness."""

import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
import check_moltis  # noqa: E402


class Pins(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.rev = "a" * 40
        self.git = "https://example.org/sheprd"
        self.manifest = self.root / "Cargo.toml"
        self.manifest.write_text(f"""[workspace.dependencies]
herdr-chat-protocol = {{ package = "sheprd-chat-protocol", git = "{self.git}", rev = "{self.rev}" }}
sheprd-client = {{ git = "{self.git}", rev = "{self.rev}" }}
""")
        self.lock = self.root / "Cargo.lock"
        self.lock.write_text("".join(
            f'[[package]]\nname = "{name}"\nsource = "git+{self.git}?rev={self.rev}#{self.rev}"\n'
            for name in ("sheprd-chat-protocol", "sheprd-client")
        ))

    def test_same_git_commit_and_lock(self):
        check_moltis.pins(self.root)

    def test_unrelated_revisions(self):
        self.manifest.write_text(self.manifest.read_text().replace(self.rev, "b" * 40, 1))
        with self.assertRaisesRegex(ValueError, "same commit"):
            check_moltis.pins(self.root)

    def test_manifest_override_even_when_the_lock_still_points_to_git(self):
        with self.manifest.open("a") as manifest:
            manifest.write(f'[patch."{self.git}"]\nlocal = {{package = "sheprd-client", path = "../local"}}\n')
        with self.assertRaisesRegex(ValueError, "local patches"):
            check_moltis.pins(self.root)

    def test_local_patch_or_stale_lock(self):
        old = self.lock.read_text()
        for bad in (old.replace(self.rev, "b" * 40), old.split("source")[0],
                    old + '[[package]]\nname = "sheprd-client"\n'):
            with self.subTest(lock=bad), self.assertRaisesRegex(ValueError, "Cargo.lock"):
                self.lock.write_text(bad)
                check_moltis.pins(self.root)


@unittest.skipUnless(os.name == "posix", "Simple embeds sheprd-acp on Unix")
class Bundle(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        app = self.root / "bundle/app"
        self.page = app / "mods/settings-models/main.luau"
        self.page.parent.mkdir(parents=True)
        self.page.touch()
        self.chat = app / "providers/chat/provider.toml"
        self.chat.parent.mkdir(parents=True)
        self.chat.write_text('[settings]\nmodels = "settings-models"\n')
        self.program = self.root / "sheprd-acp"
        self.snapshot = {"version": 1, "event": "result", "snapshot": {
            "profile": "simple", "providers": [], "default_choice": None,
            "catalog": [{"kind": "custom", "available": True},
                        {"kind": "openai-codex", "available": True, "supports_oauth": True}],
        }}

    def helper(self, agent="moltis", disabled=("codex",), *, modern=False):
        self.program.write_text(f"""#!{sys.executable}
import json, os, sys
assert 'OPENAI_API_KEY' not in os.environ
assert os.environ['SHEPRD_PROVIDER_PROFILE'] == 'simple'
assert os.path.samefile('.', os.environ['HOME'])
if sys.argv[1:] == ['agents', '--json']:
    off = os.environ.get("SHEPRD_DISABLE_MOLTIS") == "1"
    if {modern!r} and os.environ.get("SHEPRD_DISABLE_LUMEN") == "1":
        off = True
    agents = {disabled!r} if off else ("codex", {agent!r})
    print(json.dumps({{'agents': [{{'agent': name}} for name in agents]}}))
else:
    assert sys.argv[1:] == ['providers', '--json']
    assert json.loads(input()) == {{'version': 1, 'profile': 'simple', 'op': 'snapshot'}}
    print({json.dumps(self.snapshot)!r})
""")
        self.program.chmod(0o700)

    def check(self):
        check_moltis.bundle(self.program, self.root)

    def test_lumen_inventory(self):
        self.helper(agent="lumen", modern=True)
        self.check()

    def test_lumen_inventory_requires_the_new_rollback_switch(self):
        self.helper(agent="lumen")
        with self.assertRaisesRegex(ValueError, "rollback"):
            self.check()

    def test_embedded_program_gets_disposable_profile(self):
        self.helper()
        with patch.dict(os.environ, OPENAI_API_KEY="fixture", SHEPRD_PROVIDER_PROFILE="sheprd",
                        SHEPRD_DISABLE_MOLTIS="1", SHEPRD_DISABLE_LUMEN="1"):
            self.check()

    def test_rollback_must_hide_only_moltis(self):
        for disabled in (("codex", "moltis"), (), ("codex", "opencode")):
            with self.subTest(disabled=disabled):
                self.helper(disabled=disabled)
                with self.assertRaisesRegex(ValueError, "rollback"):
                    self.check()

    def test_external_and_older_helpers_do_not_qualify(self):
        with self.assertRaisesRegex(ValueError, "embedded"):
            self.check()
        self.helper("codex")
        with self.assertRaisesRegex(ValueError, "offer Lumen"):
            self.check()
        self.program.rename(self.root / "other")
        self.program.symlink_to("other")
        with self.assertRaisesRegex(ValueError, "embedded"):
            self.check()

    def test_missing_page_and_wrong_binding(self):
        self.helper()
        self.chat.write_text('[settings]\nmodels = "different"\n')
        with self.assertRaisesRegex(ValueError, "Models page"):
            self.check()
        self.chat.write_text('[settings]\nmodels = "settings-models"\n')
        self.page.unlink()
        with self.assertRaisesRegex(ValueError, "Models page"):
            self.check()

    def test_incompatible_protocol_or_dirty_profile(self):
        for changes in ({"version": 2}, {"event": "error"}):
            with self.subTest(changes=changes), patch.dict(self.snapshot, changes):
                self.helper()
                with self.assertRaisesRegex(ValueError, "protocol"):
                    self.check()
        for changes in ({"profile": "sheprd"}, {"providers": [{}]}, {"default_choice": "old"},
                        {"catalog": []}, {"catalog": self.snapshot["snapshot"]["catalog"][:1]}):
            with self.subTest(changes=changes), patch.dict(self.snapshot["snapshot"], changes):
                self.helper()
                with self.assertRaises(ValueError):
                    self.check()
