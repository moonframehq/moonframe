"""Which files moonframe.dev/download/ leads to: website/tools/downloads.py."""
from pathlib import Path
import sys
import unittest

from plan import RELEASED, ROOT, plan

sys.path.insert(0, str(ROOT / "website/tools"))
import cloudflare  # noqa: E402
import downloads  # noqa: E402

GITHUB = "https://github.com/moonframehq/moonframe/releases"
APPS = [{"name": "simple", "title": "Simple", "windows": False},
        {"name": "t3-overview", "title": "T3 Overview", "windows": True}]


def release(tag, *stems, live=True, targets=downloads.TARGETS.values()):
    version = tag.rsplit("v", 1)[1]
    return {"tag": tag, "live": live, "assets": [f"{stem}-{version}-{target}" for stem in stems for target in targets]}


class Downloads(unittest.TestCase):
    def links(self, *releases):
        rows = [line.split() for line in downloads.redirects(APPS, releases)]
        self.assertEqual({code for _, _, code in rows}, {"302"})
        return {source: target for source, target, _ in rows}

    def test_the_highest_version_wins(self):
        links = self.links(release("apps-v1.9.0", "Simple"), release("apps-v1.11.43", "Simple"),
                           release("apps-v1.11.5", "Simple"), release("v2.0.0", "Simple"))
        self.assertEqual(links["/download/simple/mac"],
                         f"{GITHUB}/download/apps-v1.11.43/Simple-1.11.43-universal-apple-darwin.dmg")
        self.assertEqual(links["/download/simple/notes"], f"{GITHUB}/tag/apps-v1.11.43")

    def test_drafts_and_betas_are_not_offered(self):
        links = self.links(release("apps-v1.11.43", "Simple"), release("apps-v1.11.51", "Simple", live=False))
        self.assertIn("/apps-v1.11.43/", links["/download/simple/mac"])
        with self.assertRaises(SystemExit):
            self.links(release("apps-v1.11.51", "Simple", live=False))

    def test_a_missing_file_comes_from_the_last_release_that_has_it(self):
        mac = [downloads.TARGETS["mac"]]
        links = self.links(release("apps-v1.11.43", "Simple"), release("apps-v1.11.51", "Simple", targets=mac))
        self.assertIn("/apps-v1.11.51/", links["/download/simple/mac"])
        self.assertIn("/apps-v1.11.43/", links["/download/simple/linux"])
        # Never released: the newest release's page, not a missing file.
        self.assertEqual(links["/download/t3-overview/mac"], f"{GITHUB}/tag/apps-v1.11.51")

    def test_an_app_released_on_its_own_is_the_newest(self):
        links = self.links(release("simple-v1.11.60", "Simple"), release("apps-v1.11.58", "Simple", "T3-Overview"),
                           release("simple-v1.11.57", "Simple"))
        self.assertIn("/simple-v1.11.60/Simple-1.11.60-", links["/download/simple/mac"])
        self.assertEqual(links["/download/simple/notes"], f"{GITHUB}/tag/simple-v1.11.60")
        self.assertIn("/apps-v1.11.58/", links["/download/t3-overview/mac"])
        links = self.links(release("simple-v1.11.60", "Simple"), release("apps-v1.11.61", "Simple"))
        self.assertIn("/apps-v1.11.61/", links["/download/simple/mac"])

    def test_windows_only_for_apps_that_run_on_it(self):
        links = self.links(release("apps-v1.11.43", "Simple", "T3-Overview"))
        self.assertNotIn("/download/simple/windows", links)
        self.assertTrue(links["/download/t3-overview/windows"].endswith("/T3-Overview-1.11.43-x86_64-pc-windows-msvc-setup.exe"))

    def test_products_follow_their_own_releases(self):
        self.assertEqual({*downloads.PRODUCTS, "lumen"}, RELEASED)
        apps = release("apps-v1.11.43", "Simple")
        links = self.links(apps)
        self.assertEqual(links["/download/moonmail/mac"], GITHUB)
        self.assertIn("/moonmap/releases/download/v1.0.1/", links["/download/moonmap/mac"])
        links = self.links(apps, release("moonmail-v0.1.51", "Moonmail"), release("moonmap-v1.0.51", "Moonmap"))
        for name, version in (("moonmail", "0.1.51"), ("moonmap", "1.0.51")):
            self.assertEqual(links[f"/download/{name}/mac"], f"{GITHUB}/download/{name}-v{version}/"
                             f"{name.capitalize()}-{version}-universal-apple-darwin.dmg")

    def test_lumen_needs_one_complete_production_release(self):
        apps = release("apps-v1.11.43", "Simple")
        cli = release("lumen-v0.1.10", "Lumen", targets=[
            "universal-apple-darwin.tar.gz", "x86_64-unknown-linux-gnu.tar.gz", "aarch64-unknown-linux-gnu.tar.gz"])
        cli["assets"].extend(["SHA256SUMS", "lumen-cli_0.1.10_amd64.deb", "lumen-cli_0.1.10_arm64.deb"])
        partial = release("lumen-v0.1.11", "Lumen")
        self.assertNotIn("/download/lumen/notes", self.links(apps, partial, {**cli, "live": False}))
        links = self.links(apps, partial, cli)
        self.assertEqual(links["/download/lumen/notes"], f"{GITHUB}/tag/lumen-v0.1.10")
        for platform in ("amd64.deb", "arm64.deb", "linux-x64", "linux-arm64", "mac"):
            url = links[f"/download/lumen/{platform}"]
            self.assertTrue(url.startswith(f"{GITHUB}/download/lumen-v0.1.10/"))
            self.assertIn(url.rsplit("/", 1)[1], cli["assets"])

    def test_every_link_on_the_pages_has_a_redirect(self):
        # The pages are generated from the same names; these are written by hand.
        links = self.links(release("apps-v1.11.43", "Simple"))
        page = (Path(ROOT) / "website/site/moonmail/index.html").read_text()
        used = {part.split('"')[0] for part in page.split('href="')[1:] if part.startswith("/download/")}
        self.assertEqual(len(used), 6)
        self.assertLessEqual(used, set(links))

    def test_the_links_come_before_wildcards(self):
        """Cloudflare refuses a deploy with over 100 rules from the first wildcard on."""
        committed = (Path(ROOT) / "website/site/_redirects").read_text()
        links = [f"/download/app-{n}/mac https://example.com/{n} 302" for n in range(150)]
        rules = cloudflare.exact_first(committed + "\n".join(links) + "\n").splitlines()
        wild = ["*" in rule.split()[0] for rule in rules]
        self.assertEqual(wild, sorted(wild))
        self.assertLess(sum(wild), 100)
        self.assertLessEqual(set(links), set(rules))
        self.assertIn("/docs/*", [rule.split()[0] for rule in rules])

    def test_a_change_to_the_links_runs_these_tests(self):
        for name in ("apps", "cloudflare", "downloads"):
            self.assertTrue(plan([f"website/tools/{name}.py"])["planner"], name)


if __name__ == "__main__":
    unittest.main()
