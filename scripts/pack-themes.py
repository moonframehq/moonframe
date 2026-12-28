#!/usr/bin/env python3
"""Pack iTerm2-Color-Schemes' Ghostty themes into assets/themes/collection.txt.

    git clone https://github.com/mbadolato/iTerm2-Color-Schemes /tmp/schemes
    python3 -I scripts/pack-themes.py /tmp/schemes/ghostty

Each line is a theme: its name, a tab, then its colors as `rrggbb`: the
background, foreground, cursor, selection, and the 16 terminal colors. Put the
revision it was packed from in assets/themes/NOTICE.md.
"""

from pathlib import Path
import re
import sys

OUT = Path(__file__).resolve().parent.parent / "assets/themes/collection.txt"
KEYS = ("background", "foreground", "cursor-color", "selection-background")


def color(value):
    digits = value.strip().removeprefix("#").lower()
    if not re.fullmatch(r"[0-9a-f]{6}", digits):
        raise ValueError(f"bad color {value!r}")
    return digits


def line(path):
    if "\t" in path.name or "\n" in path.name:
        raise ValueError("a name with a tab or a line break")
    colors, palette = {}, {}
    for entry in path.read_text(encoding="utf-8").splitlines():
        key, _, value = (part.strip() for part in entry.partition("="))
        if key == "palette":
            index, _, shade = value.partition("=")
            palette[int(index)] = color(shade)
        elif key in KEYS:
            colors[key] = color(value)
    row = [colors[key] for key in KEYS] + [palette[index] for index in range(16)]
    return f"{path.name}\t{' '.join(row)}\n"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    files = (path for path in Path(sys.argv[1]).iterdir() if path.is_file())
    lines = []
    for path in sorted(files, key=lambda path: (path.name.lower(), path.name)):
        try:
            lines.append(line(path))
        except (KeyError, ValueError) as problem:
            sys.exit(f"{path.name}: {problem}")
    OUT.write_text("".join(lines), encoding="utf-8", newline="\n")
    print(f"{len(lines)} themes in {OUT}")


if __name__ == "__main__":
    main()
