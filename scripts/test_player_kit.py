"""The player's kit holds what its manifest approves, and nothing else."""

import json
from pathlib import Path
import re
import shutil
import tempfile
import unittest

import player_kit
from sealed_plan import manifest

ROOT = player_kit.ROOT
LAYOUT = (ROOT / "crates/moonframe-player-kit/src/layout.rs").read_text(encoding="utf-8")


def constant(name):
    return re.search(rf'pub const {name}: &str = "([^"]*)";', LAYOUT)[1]


class RepositoryTests(unittest.TestCase):
    """The kit this checkout would build."""

    @classmethod
    def setUpClass(cls):
        cls.work = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.work.cleanup)
        cls.plan = player_kit.plan(Path(cls.work.name))
        cls.kit = Path(cls.work.name) / "kit"
        player_kit.stage(cls.plan, cls.kit)

    def test_it_ships_no_mods_and_no_providers(self):
        self.assertEqual(self.plan.entries["mods"], {})
        self.assertEqual(self.plan.chosen["providers"], set())
        self.assertLessEqual(self.plan.chosen["features"], player_kit.FEATURES)
        for name in ("mods", "providers"):
            self.assertEqual(list(self.kit.rglob(name)), [])

    def test_each_approved_component_is_there_in_its_own_layer(self):
        approved = manifest(ROOT / player_kit.SHELL / "moonframe.toml")["bundle"]["components"]
        self.assertLessEqual(set(approved), self.plan.chosen["components"])
        for name in self.plan.chosen["components"]:
            simple = (ROOT / "apps/simple/components" / f"{name}.luau").is_file()
            layer = "bundle/app" if simple else "app"
            self.assertTrue((self.kit / layer / "components" / f"{name}.luau").is_file(), name)

    def test_what_the_examples_import_is_approved(self):
        for example in ("leads", "hours"):
            text = (ROOT / f"apps/simple/examples/{example}/window/main.luau").read_text(encoding="utf-8")
            self.assertLessEqual(player_kit.references(text, set()).components, self.plan.chosen["components"])

    def test_the_shell_mounts_the_window_its_records_are_kept_under(self):
        shell = (self.kit / "bundle/app/main.luau").read_text(encoding="utf-8")
        self.assertIn(f'"{constant("MODULE")}", id = "{constant("MOUNT_ID")}"', shell)
        self.assertIn("props = { shown = true, alone = true }", shell)

    def test_the_format_and_the_layout_are_the_ones_the_player_reads(self):
        info = (ROOT / "crates/moonframe-player-kit/src/info.rs").read_text(encoding="utf-8")
        self.assertEqual(int(re.search(r"FORMAT: u32 = (\d+);", info)[1]), player_kit.FORMAT)
        self.assertEqual(set(player_kit.LAYERS), {constant("TOOLBOX"), constant("PROFILE")})
        self.assertTrue((self.kit / constant("MANIFEST")).is_file())


class KitTests(unittest.TestCase):
    """A small repository, to break."""

    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name) / "repository"
        self.work = Path(work.name) / "work"
        self.work.mkdir()
        self.write("LICENSE", "MIT")
        self.write("app/style.luau", "return style {}")
        self.write("app/components/list.luau", 'local row = use "row"\nreturn component {}')
        self.write("app/components/row.luau", "return component {}")
        self.write("app/mods/clock/main.luau", "return mod {}")
        self.write("app/providers/chat/provider.toml", 'kind = "native"\nstart = "always"\n')
        self.write("apps/simple/style.luau", "return style {}")
        self.write("apps/simple/components/row.luau", "return component {}")
        self.write("apps/simple/components/unused.luau", "return component {}")
        self.write("apps/simple/mods/settings/main.luau", "return mod {}")
        self.write("apps/simple-player/main.luau", "return mod {}")
        self.write("apps/simple-player/README.md", "")
        self.approve("list")

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def approve(self, *names):
        self.write("apps/simple-player/moonframe.toml",
                   f'[bundle]\ncomponents = {json.dumps(names)}\n')

    def stage(self):
        shutil.rmtree(self.work)
        self.work.mkdir()
        found = player_kit.plan(self.work, self.root)
        player_kit.stage(found, self.work / "kit", self.root)
        return found

    def sealed(self):
        found = self.stage()
        kit = self.work / "kit"
        (kit / player_kit.EXECUTABLE).write_text("player")
        player_kit.seal(kit, found.chosen["components"], "1.2.3", ["arm64"])
        return kit

    def test_it_holds_the_closure_and_nothing_else(self):
        self.stage()
        self.assertEqual(set(player_kit.contents(self.work / "kit")), {
            "LICENSE", "app/style.luau", "app/components/list.luau", "bundle/app/style.luau",
            "bundle/app/components/row.luau", "bundle/app/main.luau", "bundle/app/moonframe.toml"})

    def test_a_component_that_needs_more_is_refused(self):
        for source, why in (
            ("return component { view = function(_, app) return app.chat end }", "reads"),
            ('return component { to = "provider:chat" }', "no providers|missing providers|missing provider"),
            ("return component { build = function(p) return use(p.name) {} end }", "computed components"),
            ("return component { build = function() return ui.terminal {} end }", "terminal"),
            ("-- feature: torrent\nreturn component {}", "feature torrent"),
        ):
            with self.subTest(source=source):
                self.write("app/components/list.luau", source)
                with self.assertRaisesRegex(ValueError, why):
                    self.stage()

    def test_a_file_that_slips_in_is_refused(self):
        self.write("apps/simple-player/mods/extra/main.luau", "return mod {}")
        self.stage()  # only its shell and manifest are taken
        found = player_kit.plan(Path(tempfile.mkdtemp(dir=self.work)), self.root)
        (found.app / "helper.sh").write_text("echo")
        with self.assertRaisesRegex(ValueError, "unexpected .*helper.sh"):
            player_kit.stage(found, self.work / "other", self.root)

    def test_kit_json_names_every_file_by_its_hash(self):
        kit = self.sealed()
        data = json.loads((kit / "kit.json").read_text())
        self.assertEqual(data["player"], "1.2.3")
        self.assertEqual(data["components"], ["list", "row"])
        self.assertEqual(set(data["files"]), set(player_kit.contents(kit)))
        player_kit.verify(kit)

    def test_a_changed_missing_added_or_linked_file_is_told(self):
        for change, why in (
            (lambda kit: (kit / "app/style.luau").write_text("changed"), "changed"),
            (lambda kit: (kit / "app/style.luau").unlink(), "missing"),
            (lambda kit: (kit / "extra").write_text(""), "unexpected"),
            (lambda kit: (kit / "link").symlink_to(kit / "LICENSE"), "links"),
        ):
            with self.subTest(why=why):
                kit = self.sealed()
                try:
                    change(kit)
                except OSError as error:  # Windows, where links need a right
                    self.skipTest(str(error))
                with self.assertRaisesRegex(ValueError, why):
                    player_kit.verify(kit)

    def test_signing_reseals_and_adds_nothing(self):
        kit = self.sealed()
        (kit / player_kit.EXECUTABLE).write_text("signed")
        player_kit.seal(kit)
        player_kit.verify(kit)
        self.assertEqual(json.loads((kit / "kit.json").read_text())["architectures"], ["arm64"])
        (kit / "extra").write_text("")
        with self.assertRaisesRegex(ValueError, "unexpected"):
            player_kit.seal(kit)


if __name__ == "__main__":
    unittest.main()
