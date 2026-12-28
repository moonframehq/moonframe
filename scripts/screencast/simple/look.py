"""The film's type and colors, which are those of Simple's icon, and its scenes by name."""
import json
import subprocess
from functools import cache
from pathlib import Path

HERE = Path(__file__).parent
BLUE, CREAM = "#15527b", "#f6e7c8"
STRIPES = [CREAM, "#f2b33d", "#e8642c", "#c63d26"]
HEAVY, BOLD, MEDIUM = 0.5, 0.36, 0.23

# The scenes' names, in their order.
SCENES = [scene["name"] for scene in json.loads((HERE / "features/simple-tour.json").read_text())["segments"]]


def number(scene):
    """Which scene of the film it is, from 1."""
    return SCENES.index(scene) + 1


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
