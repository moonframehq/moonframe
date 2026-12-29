#!/usr/bin/env python3
"""Writes what is new in one app's release, from the notes GitHub generates
for it on stdin: only the pull requests named for the app ("Simple: a map of
your disk"), without the name. The app lists these lines as it offers the
update (crates/moonframe-packages/src/update/notes.rs).

    gh api -X POST repos/OWNER/REPO/releases/generate-notes ... --jq .body |
        app-notes.py TITLE
    app-notes.py --since NAME < TAGS

The second says which release those notes start from, of the tags in
production, one a line: the app's own last one. A release of all the apps
lists nothing new, so what came between would be lost; it only counts for an
app never released alone. Prints nothing for an app never out.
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


def since(name, tags):
    for prefix in (f"{name}-v", "apps-v"):
        versions = {tag: tuple(map(int, found.groups())) for tag in tags
                    if (found := re.fullmatch(re.escape(prefix) + r"(\d+)\.(\d+)\.(\d+)", tag))}
        if versions:
            return max(versions, key=versions.get)
    return ""


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--since":
        print(since(sys.argv[2], sys.stdin.read().split()))
        sys.exit()
    if len(sys.argv) != 2:
        raise SystemExit("usage: app-notes.py TITLE < GENERATED_NOTES, or app-notes.py --since NAME < TAGS")
    print(app_notes(sys.stdin.read(), sys.argv[1]))
