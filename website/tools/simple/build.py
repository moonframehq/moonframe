#!/usr/bin/env python3
"""Builds the live Simple on moonframe.dev/simple/ from the app's own files.

    python3 website/tools/simple/build.py          # write site/simple/live/
    python3 website/tools/simple/build.py --check  # fail when it is stale
"""
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
OUT = ROOT / "website/site/simple/live"
ICONS = (ROOT / "assets/icons", ROOT / "crates/moonframe-rune/icons")


def build():
    scenes = json.loads((HERE / "scenes.json").read_text())
    windows, components, icons = {}, {}, set()

    def need(source):
        icons.update(re.findall(r'(?:icon = |ui\.icon )"([a-z0-9-]+)"', source))
        for name in re.findall(r'^local \w+ = use "([a-z0-9-]+)"', source.split("return component")[0], re.M):
            if name not in components:
                components[name] = (ROOT / f"app/components/{name}.luau").read_text()
                need(components[name])

    for scene in scenes:
        source = (HERE / f"windows/{scene['id']}.luau").read_text()
        need(source)
        for step, turn in enumerate(scene["steps"], 1):
            turn["code"] = windows[f"{scene['id']}-{step}"] = source.replace("{step}", str(step))
    icons.add("check")

    # Not named .luau: it is generated, and the checks on our Luau are for its parts.
    # Each file is a function of its own, as each is a chunk in the app.
    chunks = [(HERE / "prelude.luau").read_text()]
    for table, files in (("FILES", components), ("WINDOWS", windows)):
        for name, source in sorted(files.items()):
            chunks.append(f'{table}["{name}"] = function()\n{source}\nend\n')
    chunks.append((HERE / "postlude.luau").read_text())

    def svg(name):
        path = next(folder / f"{name}.svg" for folder in ICONS if (folder / f"{name}.svg").is_file())
        return re.sub(r"\s+", " ", path.read_text()).strip()

    data = {"scenes": scenes, "icons": {name: svg(name) for name in sorted(icons)}}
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
