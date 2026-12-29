#!/usr/bin/env python3
"""Writes what is new in one app's release, from the notes GitHub generates
for it on stdin: only the pull requests named for the app ("Simple: a map of
your disk"), without the name. The app lists these lines as it offers the
update (crates/moonframe-packages/src/update/notes.rs).

    gh api -X POST repos/OWNER/REPO/releases/generate-notes ... --jq .body |
        app-notes.py TITLE
"""

import re
import sys

LINE = re.compile(r"^[*-] (?P<what>.+?)(?P<credit> by @\S+ in https://\S+)?$")


def app_notes(generated, title):
    lines = []
    for line in generated.splitlines():
        found = LINE.match(line.strip())
        if not found:
            continue
        name, colon, what = found["what"].partition(":")
        what = what.strip()
        if not colon or not what or name.strip().lower() != title.lower():
            continue
        lines.append(f"* {what[0].upper()}{what[1:]}{found['credit'] or ''}")
    return "\n".join(lines)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: app-notes.py TITLE < GENERATED_NOTES")
    print(app_notes(sys.stdin.read(), sys.argv[1]))
