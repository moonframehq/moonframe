#!/usr/bin/env python3
"""The Luau apps of this repository: each folder of apps/ and examples/ with a
moonframe.toml that has an [app] table. Those run on Moonframe's own binary,
as profiles; the products in apps/ with a binary of their own have none.

    profiles.py          every app's folder, one a line, by name
    profiles.py apps     only those in apps/ (or examples)
    profiles.py find X   the folder of the app called X; fails if there is none
    profiles.py titles   each app's name and title, to read
"""

from pathlib import Path
import sys
import tomllib

ROOT = Path(__file__).resolve().parent.parent
PLACES = ("apps", "examples")


def is_app(folder):
    manifest = folder / "moonframe.toml"
    return manifest.is_file() and "app" in tomllib.loads(manifest.read_text(encoding="utf-8"))


def profiles(root=ROOT, places=PLACES):
    """Each app's folder, by the folder's name. A profile is opened by name,
    so two apps may not share one."""
    found = {}
    for place in places:
        for manifest in sorted((root / place).glob("*/moonframe.toml")):
            folder = manifest.parent
            if not is_app(folder):
                continue
            if folder.name in found:
                raise SystemExit(f"two apps are called {folder.name}: {found[folder.name]} and {folder}")
            found[folder.name] = folder
    return dict(sorted(found.items()))


def main():
    what = sys.argv[1:]
    if not what or (len(what) == 1 and what[0] in PLACES):
        for folder in profiles(places=what or PLACES).values():
            print(folder.relative_to(ROOT).as_posix())
    elif what == ["titles"]:
        for name, folder in profiles().items():
            app = tomllib.loads((folder / "moonframe.toml").read_text(encoding="utf-8"))["app"]
            print(f"  {name:<14} {app.get('title', name)}")
    elif len(what) == 2 and what[0] == "find":
        folder = profiles().get(what[1])
        if folder is None:
            raise SystemExit(f"No app is called {what[1]}.")
        print(folder.relative_to(ROOT).as_posix())
    else:
        raise SystemExit("usage: profiles.py [apps | examples | titles | find NAME]")


if __name__ == "__main__":
    main()
