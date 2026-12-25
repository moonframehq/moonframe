#!/usr/bin/env python3
"""Makes Simple's Commonplace plugin from the view Moonbase embeds.

Both are the same notes, journal and wiki over the same engine. Moonbase's
(apps/moonbase/crates/moonbase/embed) is the one to edit; this writes its
mod, components and style into examples/plugins/commonplace under
Commonplace's name. The plugin's manifest, README and provider are its own.
`--check` fails when the plugin is out of date instead of writing it.
"""

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE = ROOT / "apps/moonbase/crates/moonbase/embed"
PLUGIN = ROOT / "examples/plugins/commonplace"

HEAD = """\
-- Generated from {source} by `just commonplace-plugin`: edit that file.

"""

# What differs in a plugin's mod: each must be there exactly once.
MOD = [
    ('local PROVIDER = "provider:moonbase:app"', 'local PROVIDER = "provider:notes"'),
    ('\ttitle = "Moonbase",\n', '\tregion = "activity",\n\ttab = { title = "Commonplace", icon = "book-open" },\n'),
    # Every plugin of Simple can read `app.notes` and hear a topic, so what the
    # vault holds comes to this one alone, and it says nothing of what is open.
    ('app["moonbase:app"]', "state.views.summary"),
    ("again: boolean?): { any }\n\tlocal sends: { any } = {}\n", 'again: boolean?): { any }\n\tlocal sends: { any } = { { to = PROVIDER, msg = { watch = { id = "summary", kind = "summary" } } } }\n'),
    # Simple keeps the mod loaded beside the one its bar shows: only the shown
    # one asks for notes or reads them, so nothing starts until the plugin is opened.
    ("init = function(previous: State?): (State, { any })", "init = function(previous: State?, props: any): (State, { any })"),
    ("\t\tstate.ws_seen = nil\n\t\treturn state, watches(state, true)\n", "\t\tstate.ws_seen = nil\n\t\treturn state, if props and props.shown then watches(state, true) else {}\n"),
    ("view = function(state: State, app)\n", 'view = function(state: State, app, props: any)\n\t\tif not (props and props.shown) then\n\t\t\treturn ui.icon "book-open"\n\t\tend\n'),
    ('\ttable.insert(sends, { to = "topic:moonbase/open", msg = { path = path } })\n', ""),
]

# An entry's style applies to it alone, a plugin's to the whole app: only the
# rules for the plugin's own classes go along.
SHARED_RULE = re.compile(r'^\t\t(?:\[")?(?!mb-)[a-z-]+(?:"\])? = \{[^\n]*\},\n', re.M)


def without_header(text: str) -> str:
    """`text` without the comment it opens with, which is about the source."""
    lines = text.splitlines(keepends=True)
    while lines and lines[0].startswith("--"):
        lines.pop(0)
    return "".join(lines).lstrip("\n")


def swap(text: str, pairs: list[tuple[str, str]], path: pathlib.Path) -> str:
    for old, new in pairs:
        if text.count(old) != 1:
            sys.exit(f"{path.relative_to(ROOT)}: expected {old!r} once, found it {text.count(old)} times")
        text = text.replace(old, new)
    return text


def generated() -> dict[pathlib.Path, str]:
    files = {PLUGIN / "mods/commonplace/main.luau": SOURCE / "main.luau", PLUGIN / "style.luau": SOURCE / "style.luau"}
    for source in sorted((SOURCE / "components").glob("*.luau")):
        files[PLUGIN / "components" / source.name] = source
    out = {}
    for path, source in files.items():
        text = without_header(source.read_text(encoding="utf-8"))
        if source.name == "main.luau":
            text = swap(text, MOD, source)
        elif source.name == "style.luau":
            text = SHARED_RULE.sub("", text)
        head = HEAD.format(source=source.relative_to(ROOT).as_posix())
        out[path] = head + text.replace("Moonbase", "Commonplace")
    return out


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    check = parser.parse_args().check
    files = generated()
    stale = [path for path, text in files.items() if not path.exists() or path.read_text(encoding="utf-8") != text]
    extra = [path for path in (PLUGIN / "components").glob("*.luau") if path not in files]
    if check:
        if stale or extra:
            names = ", ".join(str(path.relative_to(ROOT)) for path in stale + extra)
            sys.exit(f"out of date: {names}. Edit {SOURCE.relative_to(ROOT)} and run `just commonplace-plugin`.")
        return
    for path in stale:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(files[path], encoding="utf-8")
    for path in extra:
        path.unlink()


if __name__ == "__main__":
    main()
