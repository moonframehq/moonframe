"""Sealed builds preserve dependency closures and reject ambiguous pruning."""

import json
from pathlib import Path
import re
import tempfile
import unittest

from sealed_luau import references
from sealed_plan import RESERVED_SCHEMES, Plan, local_packages, manifest, profile_paths


class ScannerTests(unittest.TestCase):
    def test_comments_and_documentation_are_not_imports(self):
        refs = references('''-- use "comment"
--[=[ use "long-comment" ]=]
local note = [=[use "documentation"; app.git]=]
local text = "use \\"also-documentation\\""
local card = use -- comment
  ("card")
ui.markdown { text = note }
ui.map { pins = {} }
''', {"git"})
        self.assertEqual(refs.components, {"card"})
        self.assertFalse(refs.providers)
        self.assertEqual(refs.features, {"map", "markdown"})

    def test_what_a_live_app_asks_for_selects_its_features(self):
        refs = references('''
ui.video { source = "scan" }
ui.machine { name = "default" }
local asked = { { to = "app:awake" }, { to = "app:dock" }, { to = "app:guard" }, { to = "app:restart" },
  { to = "app:share" }, { to = "app:status-item" }, { to = "app:hotkey" }, { to = "app:launcher" }, { to = "app:pdf" } }
local notice = app.crash
local shown = app.displays
local spot = { display = "external" }
''', set())
        self.assertEqual(refs.features, {"awake", "browser", "crash", "displays", "dock", "guard", "hotkey",
                                         "launchers", "machine", "restart", "share", "status-item", "video"})

    def test_escaped_and_long_literal_imports(self):
        refs = references(r'''use "\x63ard"; use [=[badge]=]; use('\099ode')''', set())
        self.assertEqual(refs.components, {"card", "badge", "code"})

    def test_reads_and_destinations_in_every_branch(self):
        refs = references('''if false then return app.git end
return { to = "provider:docs", subscribe = { "provider/system" }, app["usage"] }
''', {"git", "docs", "system", "usage"})
        self.assertEqual(refs.providers, {"git", "docs", "system", "usage"})

    def test_computed_names_require_hints(self):
        refs = references('use("car" .. suffix); app[name]; ui[element]; local import = use', set())
        self.assertEqual({category for category, _ in refs.dynamic}, {"components", "providers", "features"})
        self.assertFalse(refs.components)

    def test_use_record_fields_are_not_imports(self):
        refs = references('''local msg = { use = template.name }
local options = { title = "Card", use = use "card" }
local action = { title = "Open"; use = template.name }
local literal = { use = "=" }
''', set())
        self.assertEqual(refs.components, {"card"})
        self.assertFalse(refs.dynamic)
        # Equality reads the importer, even immediately after a table opener.
        self.assertTrue(references('local same = { use == importer }', set()).dynamic)

    def test_interpolation_scans_expressions_but_not_text(self):
        refs = references('ui.text `app.git {app.system.cpu} {({ nested = app.usage }).nested}`', {"git", "system", "usage"})
        self.assertEqual(refs.providers, {"system", "usage"})
        refs = references('return { to = `provider:{name}` }', set())
        self.assertEqual(refs.dynamic[0][0], "providers")

    def test_terminal_engines_are_selected_per_constructor(self):
        ghostty = 'ui.terminal { id = "a", engine = "ghostty" }'
        self.assertEqual(references(ghostty, set()).features, {"terminal", "ghostty"})
        both = references(ghostty + '; ui.terminal { id = "b" }', set())
        self.assertEqual(both.features, {"terminal", "ghostty", "alacritty"})


class PlanTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.base = self.root / "builtin"
        self.app = self.root / "app"
        self.write(self.app / "moonframe.toml", '[app]\nname = "test"\nkeep = ["status"]\n')
        self.write(self.app / "main.luau", 'local card = use "card"; return mod {}')
        self.write(self.base / "style.luau", 'return style {}')
        self.write(self.base / "mods/status/main.luau", 'return mod { view = function(_, app) return app.git end }')
        self.write(self.base / "mods/unused/main.luau", 'use "missing"')
        self.write(self.base / "components/card.luau", 'local badge = use "badge"; return component {}')
        self.write(self.base / "components/badge.luau", 'return component {}')
        self.write(self.base / "components/unused.luau", 'use "missing"')
        self.write(self.base / "components/demos/card.luau", 'use "missing-demo-dependency"')
        self.write(self.base / "providers/git/provider.toml", 'kind = "native"')
        self.write(self.base / "providers/system/provider.toml", 'kind = "wasm"')

    @staticmethod
    def write(path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def plan(self, packages=()):
        return Plan(self.base, self.app, list(packages))

    def test_transitive_closure_and_native_feature(self):
        plan = self.plan()
        self.assertEqual(plan.chosen["components"], {"card", "badge"})
        self.assertEqual(plan.chosen["providers"], {"git"})
        self.assertEqual(plan.chosen["features"], {"git"})
        self.assertNotIn("wasm", plan.chosen["features"])

    def test_lightbox_keeps_video_and_awake_in_its_sealed_build(self):
        repo = Path(__file__).resolve().parent.parent
        plan = Plan(repo / "app", repo / "examples/lightbox", [])
        self.assertTrue({"video", "awake"} <= plan.chosen["features"])

    def test_simple_can_be_sealed_with_its_native_providers(self):
        repo = Path(__file__).resolve().parent.parent
        packages = local_packages(repo / "apps/simple")
        # A sealed app can't turn a plugin on: it has those Simple has on.
        self.assertIn(repo / "examples/plugins/memories", packages)
        plan = Plan(repo / "app", repo / "apps/simple", packages)
        self.assertLessEqual({"popup-desk", "agent-popups"}, plan.chosen["components"])
        self.assertIn("mcp-app", plan.chosen["components"])
        self.assertIn("web-view", plan.chosen["features"])
        self.assertIn("schedules", plan.entries["mods"])
        self.assertIn("schedule-week", plan.chosen["components"])
        self.assertLessEqual({"subagents-pill", "subagents-panel", "subagent-details", "subagent-row"},
                             plan.chosen["components"])
        self.assertNotIn("voice", plan.chosen["providers"])
        self.assertIn("memories", plan.entries["mods"])
        self.assertIn("memories", plan.chosen["features"])
        self.assertLessEqual({"learn-chats", "learn-year", "learn-data", "learn-offer", "learn-computers"},
                             plan.chosen["components"])
        self.assertIn(repo / "examples/plugins/report-issue", packages)
        self.assertIn("report-issue", plan.entries["mods"])
        self.assertIn("about", plan.chosen["providers"])
        self.assertLessEqual({"agent-map", "calendars", "connections", "launchers", "mcp-servers", "msgvault", "past", "runs"}, plan.chosen["features"])
        # Recipe suggestions are names in data, so the import scanner
        # can't see the references a generated window will make later.
        catalogue = (repo / "app/components/app-recipes.luau").read_text()
        groups = re.findall(r"components\s*=\s*\{([^}]*)\}", catalogue)
        names = {name for group in groups for name in re.findall(r'"([\w-]+)"', group)}
        self.assertIn("app-workspace", names)
        self.assertIn("record-views", names)
        self.assertLessEqual(names, plan.chosen["components"])
        # The agent reads these standalone mods as source and adapts them
        # after installation. They are not part of the app's import tree.
        templates = sorted((plan.app / "templates").glob("*.luau"))
        self.assertTrue(templates)
        resources = self.root / "resources"
        plan.stage(resources)
        for template in [*templates, *(plan.app / "examples").glob("*/window/main.luau")]:
            with self.subTest(template=template.relative_to(plan.app)):
                staged = resources / "bundle/app" / template.relative_to(plan.app)
                self.assertEqual(staged.read_bytes(), template.read_bytes())
                refs = references(staged.read_text(), plan.entries["providers"])
                for kind in plan.chosen:
                    self.assertLessEqual(getattr(refs, kind), plan.chosen[kind])
        self.assertIn("messaging", plan.chosen["features"])
        # Only the windows its agents write use the reader, and what it draws with.
        self.assertLessEqual({"feed-reader", "feed-follow", "notice"}, plan.chosen["components"])
        self.assertLessEqual({"feeds", "html"}, plan.chosen["features"])
        # The map of the user's disk, which only those windows place.
        self.assertIn("disk-map", plan.entries["mods"])
        self.assertLessEqual({"disk-window", "disk-boxes"}, plan.chosen["components"])
        self.assertIn("diskmap", plan.chosen["features"])
        # A machine's screen, which its agents name.
        self.assertIn("machine-screen", plan.chosen["components"])
        self.assertIn("machine", plan.chosen["features"])
        # Its VMs plugin brings the provider it lists them with, not the app.
        self.assertNotIn("machines", plan.chosen["providers"])
        # An example whose window is a mod of the app, which only its data names.
        self.assertIn("own-chats", plan.entries["mods"])
        self.assertLessEqual({"chats-window", "chats-reader", "chats-table"}, plan.chosen["components"])

    def test_simple_can_include_the_optional_app_tools(self):
        repo = Path(__file__).resolve().parent.parent
        app = repo / "apps/simple"
        packages = local_packages(app)
        base = Plan(repo / "app", app, packages)
        plugins = {Path(path).name: (app / path).resolve() for path in base.metadata["plugins"]}
        catalogue = (repo / "app/components/app-recipes.luau").read_text()
        self.assertLessEqual(set(re.findall(r'plugin\s*=\s*"([\w-]+)"', catalogue)), plugins.keys())
        tools = {
            "agent-desk", "audio-studio", "commonplace", "data-sources", "documents", "downloads", "film-lab",
            "launcher", "live-instruments", "planner", "video-studio", "window-manager",
        }
        self.assertTrue(tools.isdisjoint(base.entries["mods"]))
        enabled = Plan(repo / "app", app, [*packages, *(plugins[name] for name in sorted(tools))])
        self.assertLessEqual(tools, enabled.entries["mods"].keys())
        providers = {"audio", "data_sources", "edit", "launcher_apps", "library", "notes", "photo", "planner", "signalbench", "torrent"}
        self.assertTrue(providers.isdisjoint(base.chosen["providers"]))
        self.assertLessEqual(providers, enabled.chosen["providers"])
        self.assertLessEqual({"audio", "documents", "hotkey", "notes", "photo", "planner", "torrent", "tracks"}, enabled.chosen["features"])

    def simple_without(self, plugin):
        repo = Path(__file__).resolve().parent.parent
        app = repo / "apps/simple"
        requires = manifest(app / "moonframe.toml")["app"]["requires"]
        layers = [app] + [(app / path).resolve() for path in requires]
        linked = "".join(
            f'[package."local/{path.name}"]\nurl = {json.dumps(str(path))}\nlink = true\n'
            for path in layers
        )
        folder = self.root / "user/profiles/simple"
        self.write(folder / "packages.toml", linked + (
            f'[package."bundled/{plugin}"]\nurl = "{plugin}"\nbundled = true\nenabled = false\n'
        ))
        return Plan(repo / "app", *profile_paths(self.root / "user", "simple"))

    def test_simple_can_be_sealed_with_its_memories_turned_off(self):
        plan = self.simple_without("memories")
        self.assertNotIn("memories", plan.chosen["providers"] | plan.chosen["features"])
        self.assertFalse(any(name.startswith("learn-") for name in plan.chosen["components"]))
        self.assertIn("quiet-chat", plan.chosen["components"])
        self.assertIn("past", plan.chosen["providers"])

    def test_simple_can_be_sealed_with_a_default_on_window_plugin_turned_off(self):
        plan = self.simple_without("disk-map")
        self.assertNotIn("disk-map", plan.entries["mods"])
        self.assertNotIn("disk-window", plan.chosen["components"])
        self.assertNotIn("diskmap", plan.chosen["providers"] | plan.chosen["features"])

    def test_simple_can_be_sealed_with_schedules_turned_off(self):
        plan = self.simple_without("schedules")
        self.assertNotIn("schedules", plan.entries["mods"])
        self.assertNotIn("schedule-week", plan.chosen["components"])
        self.assertIn("chat", plan.chosen["providers"])

    def test_simple_seals_tailscale_only_when_enabled(self):
        repo = Path(__file__).resolve().parent.parent
        app = repo / "apps/simple"
        packages = local_packages(app)
        base = Plan(repo / "app", app, packages)
        plugins = {Path(path).name: (app / path).resolve() for path in base.metadata["plugins"]}
        self.assertNotIn("tailscale", base.chosen["features"])
        self.assertNotIn("tailscale", base.chosen["providers"])
        enabled = Plan(repo / "app", app, [*packages, plugins["tailscale"]])
        self.assertIn("tailscale", enabled.entries["mods"])
        self.assertIn("tailscale", enabled.chosen["providers"])
        self.assertIn("tailscale", enabled.chosen["features"])

    def test_simple_can_be_sealed_with_voice_on(self):
        repo = Path(__file__).resolve().parent.parent
        app = repo / "apps/simple"
        plan = Plan(repo / "app", app, [*local_packages(app), repo / "examples/plugins/voice"])
        self.assertIn("voice", plan.chosen["providers"])
        self.assertIn("voice-settings", plan.entries["mods"])
        self.assertLessEqual({"voice-chat", "voice-mode", "voice-answers"}, plan.chosen["components"])

    def test_document_capabilities_can_be_requested_explicitly(self):
        for feature in ("math", "syntax"):
            with self.subTest(feature=feature):
                self.write(self.app / "moonframe.toml",
                           f'[app]\nname = "test"\n[bundle]\nfeatures = ["{feature}"]\n')
                self.assertIn(feature, self.plan().chosen["features"])

    def test_writing_inputs_and_release_metadata_keep_their_capabilities(self):
        for props in ('{ prose = true }', '{ dim = mode }', '{ typewriter = true }',
                      'props', '{ [key] = value }'):
            with self.subTest(props=props):
                self.write(self.app / "main.luau", f'return ui.input({props})')
                self.assertIn("prose", self.plan().chosen["features"])
        self.write(self.app / "main.luau", 'return ui.input { multiline = true }')
        self.assertNotIn("prose", self.plan().chosen["features"])
        with (self.app / "moonframe.toml").open("a") as f:
            f.write('updates = "owner/test"\n')
        self.assertIn("updates", self.plan().chosen["features"])

    def test_staging_removes_unused_fallbacks_and_development_files(self):
        self.write(self.app / "components/card.luau", 'return component {}')
        self.write(self.app / "providers/git/provider.toml", 'kind = "static"\nfile = "data.json"')
        self.write(self.app / "providers/git/data.json", '{}')
        self.write(self.app / ".git/config", "private")
        self.write(self.app / "assets/logo.svg", "<svg/>")
        plan = self.plan()
        out = self.root / "resources"
        plan.stage(out)
        self.assertFalse((out / "app/components/card.luau").exists())
        self.assertFalse((out / "app/components/badge.luau").exists())
        self.assertFalse((out / "app/components/demos").exists())
        self.assertFalse((out / "app/providers").exists())
        self.assertFalse((out / "bundle/app/.git").exists())
        self.assertTrue((out / "bundle/app/components/card.luau").exists())
        self.assertTrue((out / "bundle/app/assets/logo.svg").exists())
        self.assertTrue((out / "bundle/app/providers/git/data.json").exists())
        self.assertNotIn("git", plan.chosen["features"])

    def test_required_package_is_below_app_and_above_toolbox(self):
        package = self.root / "shared"
        self.write(package / "components/card.luau", 'return component { build = function() return ui.browser {} end }')
        self.assertEqual(self.plan([package]).chosen["features"], {"git", "browser"})
        self.write(self.app / "components/card.luau", 'return component {}')
        self.assertEqual(self.plan([package]).chosen["features"], {"git"})

    def test_dynamic_declarations_seed_and_follow_dependencies(self):
        self.write(self.app / "main.luau", 'local item = use(name)')
        with self.assertRaisesRegex(ValueError, "computed components"):
            self.plan()
        with (self.app / "moonframe.toml").open("a") as f:
            f.write('\n[bundle.dynamic]\ncomponents = ["card"]\n')
        self.assertEqual(self.plan().chosen["components"], {"card", "badge"})

    def test_always_start_and_explicit_providers(self):
        self.write(self.base / "providers/system/provider.toml", 'kind = "wasm"\nstart = "always"')
        self.assertIn("wasm", self.plan().chosen["features"])

    def test_a_wasm_providers_capabilities_select_their_features(self):
        self.write(
            self.base / "providers/chat/provider.toml",
            'kind = "wasm"\nstart = "always"\ncapabilities = ["http", "storage", "system"]\n'
            '[http]\ngrants = ["signin"]\n',
        )
        features = self.plan().chosen["features"]
        self.assertTrue({"wasm", "http", "storage"} <= features, features)
        self.assertNotIn("files", features)

    def test_missing_import_does_not_ship_a_broken_bundle(self):
        self.write(self.app / "main.luau", 'use "missing"')
        with self.assertRaisesRegex(ValueError, "missing components: missing"):
            self.plan()

    def test_unknown_native_cannot_silently_disappear(self):
        self.write(self.app / "providers/custom/provider.toml", 'kind = "native"')
        self.write(self.app / "main.luau", 'return app.custom')
        with self.assertRaisesRegex(ValueError, "custom Rust host"):
            self.plan()

    def test_an_app_claims_only_plain_schemes_of_its_own(self):
        self.write(self.app / "moonframe.toml", '[app]\nname = "test"\nschemes = ["ok", "ok-beta.2+x"]\n')
        self.assertEqual(self.plan().schemes, ["ok", "ok-beta.2+x"])
        for bad in ('"ok"', '["https"]', '["file"]', '["OK"]', '["2ok"]', '["ok:"]', '[""]',
                    '["o k"]', '[1]', f'["{"o" * 65}"]'):
            with self.subTest(schemes=bad):
                self.write(self.app / "moonframe.toml", f'[app]\nname = "test"\nschemes = {bad}\n')
                with self.assertRaisesRegex(ValueError, "app.schemes"):
                    self.plan()

    def test_reserved_schemes_match_the_manifests(self):
        source = (Path(__file__).resolve().parent.parent
                  / "crates/moonframe-packages/src/packages/manifest.rs").read_text()
        block = re.search(r"const RESERVED_SCHEMES: &\[&str\] = &\[(.*?)\];", source, re.S)
        self.assertIsNotNone(block)
        self.assertEqual(set(re.findall(r'"([^"]+)"', block.group(1))), RESERVED_SCHEMES)

    def test_profile_uses_enabled_packages_in_id_order(self):
        folder = self.root / "user/profiles/test"
        package = self.root / "shared"
        package.mkdir()
        self.write(folder / "packages.toml", f'''[package."local/test"]
url = {json.dumps(str(self.app))}
link = true
[package."local/shared"]
url = {json.dumps(str(package))}
link = true
[package."local/missing"]
url = "missing"
enabled = false
''')
        self.assertEqual(profile_paths(self.root / "user", "test"), (self.app, [package]))

    def test_a_plugin_that_is_on_by_default_stays_as_the_user_left_it(self):
        folder, plugin = self.root / "user/profiles/test", self.root / "extra"
        plugin.mkdir()
        self.write(self.app / "moonframe.toml",
                   '[app]\nname = "test"\nplugins = ["../extra"]\nplugins_on = ["extra"]\n')
        linked = f'[package."local/test"]\nurl = {json.dumps(str(self.app))}\nlink = true\n'
        self.write(folder / "packages.toml", linked)
        self.assertEqual(profile_paths(self.root / "user", "test")[1], [plugin.resolve()])
        off = '[package."bundled/extra"]\nurl = "extra"\nbundled = true\nenabled = false\n'
        self.write(folder / "packages.toml", linked + off)
        self.assertEqual(profile_paths(self.root / "user", "test")[1], [])

    def test_linked_profile_picks_up_unlisted_local_requires(self):
        folder = self.root / "user/profiles/test"
        a_kit = self.app / "a-kit"
        z_kit = self.root / "z-kit"
        a_kit.mkdir()
        z_kit.mkdir()
        self.write(self.app / "moonframe.toml", '[app]\nname = "test"\nrequires = ["./a-kit"]\n')
        linked = (
            f'[package."local/test"]\nurl = {json.dumps(str(self.app))}\nlink = true\n'
            f'[package."local/z-kit"]\nurl = {json.dumps(str(z_kit))}\nlink = true\n'
        )
        self.write(folder / "packages.toml", linked)
        self.assertEqual(
            profile_paths(self.root / "user", "test")[1],
            [a_kit.resolve(), z_kit.resolve()],
        )

    def test_linked_profile_respects_disabled_cloned_and_escaping_requires(self):
        user = self.root / "user"
        folder = user / "profiles/test"
        kit = self.app / "kit"
        outside = self.root / "outside"
        kit.mkdir()
        outside.mkdir()
        self.write(
            self.app / "moonframe.toml",
            '[app]\nname = "test"\nrequires = ["./kit", "../outside"]\n',
        )
        # Escaping ../outside is skipped; explicitly disabled ./kit stays off.
        self.write(
            folder / "packages.toml",
            f'[package."local/test"]\nurl = {json.dumps(str(self.app))}\nlink = true\n'
            f'[package."local/kit"]\nurl = {json.dumps(str(kit))}\nlink = true\nenabled = false\n',
        )
        self.assertEqual(profile_paths(user, "test")[1], [])

        # Cloned (non-linked) apps never auto-load unlisted requires.
        cloned_profile = user / "profiles/cloned"
        cloned_app = cloned_profile / "packages/github.com/o/test"
        (cloned_app / "kit").mkdir(parents=True)
        self.write(
            cloned_app / "moonframe.toml",
            '[app]\nname = "test"\nrequires = ["./kit"]\n',
        )
        self.write(cloned_app / "main.luau", "return mod {}")
        self.write(
            cloned_profile / "packages.toml",
            '[package."github.com/o/test"]\nurl = "https://github.com/o/test"\n',
        )
        self.assertEqual(profile_paths(user, "cloned")[1], [])


if __name__ == "__main__":
    unittest.main()
