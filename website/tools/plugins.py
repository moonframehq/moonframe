#!/usr/bin/env python3
"""Check the reviewed list of plugins, site/plugins.json. See docs/plugins.md.

The app applies the same rules as it reads the list (Listing::check in
crates/moonframe-packages/src/packages/plugins.rs) and leaves out an entry
that breaks one, so it must not be published.
"""

import argparse
import json
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

LIST = Path(__file__).resolve().parents[1] / "site/plugins.json"
REQUIRED = {"repository", "commit", "apps", "title", "description"}
LONGEST = {"title": 40, "description": 160, "access": 160, "news": 300}
# As its moonframe.toml has them.
VERSIONS = ("version", "news", "moonframe")
AS_SAID = (*VERSIONS, "permissions", "needs")
VERSION = re.compile(r"[0-9]+(\.[0-9]+){0,2}")
REPOSITORY = re.compile(r"[A-Za-z0-9_-][A-Za-z0-9._-]*/[A-Za-z0-9_-][A-Za-z0-9._-]*")
# What `moonframe mod icon` prints: the icon a plugin brings, or its view.
ICONS = {"icon", "miniature"}
HOLDS = ("main.luau", "mods/", "providers/", "components/", "style.luau")


def problems(entry):
    """What is wrong with one entry."""
    if not isinstance(entry, dict):
        yield "is not an object"
        return
    for field in sorted(REQUIRED - entry.keys()):
        yield f"has no `{field}`"
    for field in sorted(entry.keys() - REQUIRED - {"access", *AS_SAID} - ICONS):
        yield f"has a field `{field}` no app reads"
    if not REPOSITORY.fullmatch(str(entry.get("repository", "a/b"))):
        yield "`repository` is not a GitHub owner/repo"
    if not re.fullmatch(r"[0-9a-f]{40}", str(entry.get("commit", "0" * 40))):
        yield "`commit` is not a full commit hash"
    apps = entry.get("apps", ["moonframe"])
    if not (isinstance(apps, list) and apps and all(re.fullmatch(r"[a-z0-9_-]+", str(app)) for app in apps)):
        yield "`apps` is not a list of app names"
    for field, longest in LONGEST.items():
        text = entry.get(field, "-")
        if not (isinstance(text, str) and text.strip() and len(text) <= longest and text.isprintable()):
            yield f"`{field}` is not 1 to {longest} plain characters"
    for field in ("version", "moonframe"):
        if not (isinstance(entry.get(field, "1"), str) and VERSION.fullmatch(entry.get(field, "1"))):
            yield f"`{field}` is not a version such as 1.2.0"
    permissions = entry.get("permissions", [])
    if not (isinstance(permissions, list) and all(isinstance(name, str) for name in permissions)):
        yield "`permissions` is not a list of names"
    needs = entry.get("needs", {})
    if not (isinstance(needs, dict) and all(
            re.fullmatch(r"[a-z0-9_-]+", app) and isinstance(version, str) and VERSION.fullmatch(version)
            for app, version in needs.items())):
        yield "`needs` is not the oldest version of each app"
    if ICONS <= entry.keys():
        yield "has both `icon` and `miniature`"
    if not re.match(r"data:image/png;base64,|\s*<", str(entry.get("icon", "<"))):
        yield "`icon` is not what `moonframe mod icon` prints"
    miniature = entry.get("miniature", {"mark": []})
    if not (isinstance(miniature, dict) and miniature.keys() in ({"mark"}, {"page"})):
        yield "`miniature` is not what `moonframe mod icon` prints"


def told(entry, manifest):
    """Where an entry says other than the `moonframe.toml` of its commit."""
    try:
        manifest = tomllib.loads(manifest)
    except tomllib.TOMLDecodeError as error:
        yield f"has a moonframe.toml that cannot be read: {error}"
        return
    if "app" in manifest:
        yield "is a whole app ([app] in moonframe.toml), not a plugin"
    plugin = manifest.get("plugin", {})
    for field in AS_SAID:
        if entry.get(field) != plugin.get(field):
            yield f"`{field}` is not what its moonframe.toml has"


def fetch(entry):
    """What is wrong with the commit an entry names, if it can be fetched."""
    def git(*args):
        return subprocess.run(["git", *args], cwd=folder, check=True, capture_output=True, text=True).stdout

    with tempfile.TemporaryDirectory() as folder:
        try:
            git("init", "--quiet")
            git("fetch", "--quiet", "--depth=1", f"https://github.com/{entry['repository']}", entry["commit"])
            files = git("ls-tree", "-r", "--name-only", "FETCH_HEAD").splitlines()
            manifest = git("show", "FETCH_HEAD:moonframe.toml") if "moonframe.toml" in files else ""
        except subprocess.CalledProcessError as error:
            yield f"cannot be fetched: {error.stderr.strip()}"
            return
    yield from told(entry, manifest)
    if not any(file.startswith(HOLDS) for file in files):
        yield "holds no mods, providers, components or style"
    providers = sorted({file.split("/")[1] for file in files if re.fullmatch(r"providers/[^/]+/provider\.toml", file)})
    if providers and "access" not in entry:
        yield f"has providers ({', '.join(providers)}) but no `access` saying what they reach"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--fetch", action="store_true", help="also fetch each commit and look at what it holds")
    args = parser.parse_args()
    entries = json.loads(LIST.read_text())["plugins"]
    found, seen = [], set()
    for number, entry in enumerate(entries, 1):
        name = entry.get("repository") if isinstance(entry, dict) else None
        wrong = list(problems(entry))
        if name and str(name).lower() in seen:
            wrong.append("is listed twice")
        seen.add(str(name).lower())
        if args.fetch and not wrong:
            wrong.extend(fetch(entry))
        found += [f"entry {number} ({name}) {problem}" for problem in wrong]
    if found:
        sys.exit("\n".join(found))
    print(f"{len(entries)} listed plugins, all sound")


if __name__ == "__main__":
    main()
