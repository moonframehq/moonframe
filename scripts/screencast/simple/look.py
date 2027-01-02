"""The film's type and colors, which are those of Simple's icon, and its scenes by name."""
import json
import subprocess
from functools import cache
from pathlib import Path

HERE = Path(__file__).parent
BLUE, CREAM = "#15527b", "#f6e7c8"
STRIPES = [CREAM, "#f2b33d", "#e8642c", "#c63d26"]
HEAVY, BOLD, MEDIUM = 0.5, 0.36, 0.23

# Recording steps and the spoken cues that belong to each one.
STEPS = json.loads((HERE / "features/simple-tour.json").read_text())["segments"]
SCENES = [step["name"] for step in STEPS]


def readings():
    blocks = (HERE / "features/simple-tour.md").read_text().split("\n## ")[1:]
    for step, block in zip(STEPS, blocks, strict=True):
        name, first, *rest = block.strip().splitlines()
        if name != step["name"] or not first.startswith("en: "):
            raise ValueError(f"Expected the English lines for {step['name']}")
        lines = [(step.get("voice_delay", 0), first.removeprefix("en: "))]
        for line in rest:
            delay, words = line.split("s: ", 1)
            lines.append((float(delay), words))
        yield name, lines


LINES = dict(readings())


def number(scene):
    """The scene's first subtitle, from 1."""
    return 1 + sum(len(LINES[name]) for name in SCENES[:SCENES.index(scene)])


@cache
def program(name="type"):
    """A Swift file of this folder, built once, as running it from source takes a second each time."""
    path = Path("target/film") / name
    source = HERE / f"{name}.swift"
    if not path.exists() or path.stat().st_mtime < source.stat().st_mtime:
        path.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["swiftc", "-O", source, "-o", path], check=True)
    return path


def text(words, size, path, weight=HEAVY, tracking=-0.035, color="#ffffff"):
    """A picture of a line of text, as large as it is."""
    subprocess.run([program(), path, words, str(size), str(weight), str(tracking), color.lstrip("#")], check=True)
    return path
