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
# The app's own examples: what was said, and the window, of each.
EXAMPLES = ROOT / "examples/simple/examples"
ICONS = (ROOT / "assets/icons", ROOT / "crates/moonframe-rune/icons")


def examples():
    """Those the page shows, which name themselves for it with `website`."""
    found = []
    for path in EXAMPLES.glob("*/example.json"):
        example = json.loads(path.read_text())
        if "website" in example:
            found.append((example["order"], {"id": path.parent.name, "label": example["website"], "steps": example["steps"]}))
    return [scene for _, scene in sorted(found, key=lambda each: each[0])]


def at_step(source, step):
    """A window as it was after `step` requests: the app shows only one."""
    source, found = re.subn(r"^local STEP = \d+$", f"local STEP = {step}", source, flags=re.M)
    if found != 1:
        raise SystemExit("a window says which request it answers in one line, `local STEP = 1`")
    return source.replace("local DRAGS = false\n", "local DRAGS = true\n")


def build():
    scenes = examples()
    windows, components, icons = {}, {}, set()

    def need(source):
        icons.update(re.findall(r'(?:icon = |ui\.icon )"([a-z0-9-]+)"', source))
        for name in re.findall(r'^local \w+ = use "([a-z0-9-]+)"', source.split("return component")[0], re.M):
            if name not in components:
                components[name] = (ROOT / f"app/components/{name}.luau").read_text()
                need(components[name])

    for scene in scenes:
        source = (EXAMPLES / scene["id"] / "window/main.luau").read_text()
        need(source)
        for step, turn in enumerate(scene["steps"], 1):
            turn["code"] = windows[f"{scene['id']}-{step}"] = at_step(source, step)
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
