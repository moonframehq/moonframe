#!/usr/bin/env python3
"""The Luau apps (scripts/profiles.py) Moonframe's releases ship: each with a [release] table in
its moonframe.toml, so an app opts in on a line of its own.

    apps.py names           one app folder name per line
    apps.py names windows   the same, without those that don't run there
    apps.py json            what the casks need, as a JSON list
    apps.py parts NAME      the folders the app is made of, one per line

A released app must run on a clean machine. `--check` cannot see a provider
whose runtime is missing, so this refuses a process provider that needs
anything but a shell, in the app or in a package it requires, unless the
app's [release] `optional` names it: a provider behind one tool, which says
what it needs when it can't start, while the rest of the app works without it.

An app whose point is something Windows lacks says `windows = false`.
"""

import json
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parent.parent.parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "scripts"))
from profiles import profiles  # noqa: E402

SHELLS = {"bash", "sh"}
TOKEN = re.compile(r"moonframe-[a-z0-9]+(-[a-z0-9]+)*\Z")


def manifest(path):
    with path.open("rb") as file:
        return tomllib.load(file)


def folders(app, data):
    """The app's folder and the local packages it requires."""
    yield app
    for wanted in data["app"].get("requires", []):
        if wanted.startswith(("./", "../")):
            yield (app / wanted).resolve()


def parts(app, root=ROOT):
    """The folders of the repository a release of the app in `app` is made of,
    beside Moonframe: its own, those of the local packages and plugins it
    names, and they name, and the `player` its [release] ships."""
    found, pending = [], [app.resolve()]
    while pending:
        folder = pending.pop(0)
        if folder in found:
            continue
        found.append(folder)
        path = folder / "moonframe.toml"
        whole = manifest(path) if path.is_file() else {}
        data = whole.get("app", {})
        player = whole.get("release", {}).get("player")
        for wanted in [*data.get("requires", []), *data.get("plugins", []), *([player] if player else [])]:
            if wanted.startswith(("./", "../")):
                pending.append((folder / wanted).resolve())
    return [folder.relative_to(root.resolve()).as_posix() for folder in found]


def runtimes(folder, optional=()):
    """What the folder's process providers run on, other than a shell."""
    for provider in sorted(folder.glob("providers/*/provider.toml")):
        if provider.parent.name in optional:
            continue
        data = manifest(provider)
        command = data.get("command") or []
        if data.get("kind") == "process" and command and command[0] not in SHELLS:
            yield f"{provider.relative_to(ROOT)} runs {command[0]}"


def apps():
    found = []
    for folder in profiles().values():
        path = folder / "moonframe.toml"
        data = manifest(path)
        release = data.get("release")
        if release is None:
            continue
        app = folder
        name = data["app"]["name"]
        if name != app.name:
            raise SystemExit(f"{path}: released apps are named after their folder")
        cask = release.get("cask", "")
        if not TOKEN.match(cask):
            raise SystemExit(f"{path}: [release] cask must be moonframe-<name>, not `{cask}`")
        description = release.get("description", "")
        if not description or len(description) > 80 or '"' in description or "\\" in description:
            raise SystemExit(f"{path}: [release] description must be one plain line of 80 at most")
        optional = set(release.get("optional", []))
        unknown = sorted(o for o in optional if not (app / "providers" / o / "provider.toml").is_file())
        if unknown:
            raise SystemExit(f"{path}: [release] optional names no provider of the app: {', '.join(unknown)}")
        problems = [p for part in folders(app, data) for p in runtimes(part, optional if part == app else ())]
        if problems:
            raise SystemExit(f"{path}: a released app needs nothing installed: " + "; ".join(problems))
        title = data["app"].get("title", name)
        windows = release.get("windows", True)
        if not isinstance(windows, bool):
            raise SystemExit(f"{path}: [release] windows is true or false")
        found.append({"name": name, "title": title, "cask": cask, "description": description, "windows": windows,
                      "folder": folder.relative_to(ROOT).as_posix()})
    if len({app["cask"] for app in found}) != len(found):
        raise SystemExit("two released apps share a cask")
    # Bundles and archives are named by title, spaces as dashes, on file
    # systems that may ignore case: one would replace the other.
    if len({app["title"].replace(" ", "-").casefold() for app in found}) != len(found):
        raise SystemExit("two released apps' titles name one bundle")
    return found


def main():
    what = sys.argv[1:]
    if what in (["names"], ["names", "windows"]):
        print("\n".join(app["name"] for app in apps() if app["windows"] or len(what) == 1))
    elif what == ["json"]:
        print(json.dumps(apps(), indent=2))
    elif len(what) == 2 and what[0] == "parts":
        folder = next((app["folder"] for app in apps() if app["name"] == what[1]), None)
        if folder is None:
            raise SystemExit(f"No released app is called {what[1]}.")
        print("\n".join(parts(ROOT / folder)))
    else:
        raise SystemExit("usage: apps.py names [windows] | json | parts NAME")


if __name__ == "__main__":
    main()
