#!/usr/bin/env python3
"""Builds the live Simple on moonframe.dev/simple/ from the app's own files.

    python3 website/tools/simple/build.py          # write site/simple/live/
    python3 website/tools/simple/build.py --check  # fail when it is stale
"""
import json
import re
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
OUT = ROOT / "website/site/simple/live"


def parts():
    app = ROOT / "apps/simple"
    meta = tomllib.loads((app / "moonframe.toml").read_text()).get("app", {})
    on = set(meta.get("plugins_on", []))
    plugins = [
        (app / rel).resolve() / "components"
        for rel in meta.get("plugins", [])
        if Path(rel).name in on
    ]
    return (ROOT / "app/components", app / "components", *plugins)


PARTS = parts()
ICONS = (ROOT / "assets/icons", ROOT / "crates/moonframe-rune/icons")


def build():
    scenes = json.loads((HERE / "scenes.json").read_text())
    windows, components, icons = {}, {}, set()

    def need(source):
        # Any word that is an icon's name: a few too many, and none missed.
        icons.update(name for name in re.findall(r'"([a-z0-9-]+)"', source)
                     if any((folder / f"{name}.svg").is_file() for folder in ICONS))
        for name in re.findall(r'^local \w+ = use "([a-z0-9-]+)"', source.split("return component")[0], re.M):
            if name not in components:
                path = next(folder / f"{name}.luau" for folder in PARTS if (folder / f"{name}.luau").is_file())
                components[name] = path.read_text()
                need(components[name])

    for path in sorted((HERE / "windows").glob("*.luau")):
        windows[path.stem] = path.read_text()
        need(windows[path.stem])
    icons.update(("arrow-up", "check", "chevron-right", "code", "square-pen", "x"))

    # Not named .luau: it is generated, and the checks on our Luau are for its parts.
    # Each file is a function of its own, as each is a chunk in the app. The
    # window is the line worker.js replaces, so it can be edited on the page.
    chunks = [(HERE / "app.luau").read_text(), (HERE / "prelude.luau").read_text()]
    for name, source in sorted(components.items()):
        chunks.append(f'FILES["{name}"] = function()\n{source}\nend\n')
    chunks.append("WINDOWS.now = function()\n--[[window]]\nend\n")
    chunks.append((HERE / "postlude.luau").read_text())

    def svg(name):
        path = next(folder / f"{name}.svg" for folder in ICONS if (folder / f"{name}.svg").is_file())
        return re.sub(r"\s+", " ", path.read_text()).strip()

    data = {"scenes": scenes, "windows": windows, "icons": {name: svg(name) for name in sorted(icons)}}
    return {OUT / "windows.txt": "".join(chunks),
            OUT / "scenes.json": json.dumps(data, indent=1, ensure_ascii=False) + "\n"}


def main():
    for path, content in build().items():
        if "--check" in sys.argv:
            if not path.is_file() or path.read_text() != content:
                raise SystemExit(f"{path} is stale. Run python3 website/tools/simple/build.py")
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)


if __name__ == "__main__":
    main()
