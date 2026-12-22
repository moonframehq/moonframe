"""Read the bundled launcher catalog once, before the guest event loop."""

import json
from pathlib import Path
import re


_MAX_BYTES = 16 * 1024
_FIELDS = {"id", "title", "detail", "key", "icon", "kind"}
_ICONS = {"notes", "files", "tasks", "convert", "tally", "split"}
# Child names, selector tags and the shutdown action share the ID namespace.
_RESERVED = {"river", "wm", "shell", "control", "signals", "shutdown"}
# Bundled panels can never opt into native code or persistent storage.
_FIXED_KINDS = {"notes": "native", "files": "native", "tasks": "saved", "tally": "saved"}


def _unique(pairs):
    value = dict(pairs)
    if len(value) != len(pairs):
        raise ValueError("duplicate catalog field")
    return value


def load(path):
    with Path(path).open("rb") as stream:
        data = stream.read(_MAX_BYTES + 1)
    if len(data) > _MAX_BYTES:
        raise ValueError("oversized catalog")
    try:
        apps = json.loads(data.decode("utf-8"), object_pairs_hook=_unique)
    except RecursionError as error:
        raise ValueError("catalog nested too deeply") from error
    if not isinstance(apps, list) or not 1 <= len(apps) <= 12:
        raise ValueError("expected an array of 1 to 12 apps")

    ids, keys = set(), set()
    for index, app in enumerate(apps):
        if (not isinstance(app, dict) or app.keys() != _FIELDS
                or not all(isinstance(value, str) for value in app.values())):
            raise ValueError(f"invalid fields at app {index}")
        name, key = app["id"], app["key"]
        if (not re.fullmatch("[a-z][a-z0-9-]{0,23}", name)
                or name in _RESERVED or name in ids):
            raise ValueError(f"invalid or duplicate id at app {index}")
        if not re.fullmatch("[A-Z]", key) or key == "Q" or key in keys:
            raise ValueError(f"invalid or duplicate key at app {index}")
        if app["icon"] not in _ICONS:
            raise ValueError(f"invalid icon at app {index}")
        if app["kind"] != _FIXED_KINDS.get(name, "panel"):
            raise ValueError(f"invalid kind at app {index}")
        for field, limit in (("title", 32), ("detail", 64)):
            label = app[field]
            if (len(label) > limit or label != label.strip() or not label.isprintable()
                    or not any(char.isalnum() for char in label)):
                raise ValueError(f"invalid {field} at app {index}")
        ids.add(name)
        keys.add(key)
    return apps


APPS = load(Path(__file__).with_name("apps.json"))
