#!/usr/bin/env python3
"""Give this checkout the versions of release NUMBER: the last number of the
framework's version, and of each product's, becomes NUMBER.

    stamp-version.py NUMBER

Every merge to main is released, so the manifests state only the first two
numbers that matter (1.11 of 1.11.0), and the release workflow's run number
is the third: it only grows, and a re-run keeps it. Cargo.lock follows, for
`--locked`. Never commit the result.
"""
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]


def stamped(version, number):
    found = re.fullmatch(r"(\d+\.\d+)\.\d+", version)
    if not found:
        raise SystemExit(f"stamp-version.py: not a MAJOR.MINOR.PATCH version: {version!r}")
    return f"{found[1]}.{number}"


def restate(text, header, version, number):
    """`text`, a manifest, with the version its `[header]` table states."""
    before, table, rest = text.partition(f"\n[{header}]\n")
    changed, count = re.subn(rf'(?m)^(version *= *)"{re.escape(version)}"', rf'\g<1>"{stamped(version, number)}"',
                             rest.partition("\n[")[0], count=1)
    if not table or not count:
        raise SystemExit(f"stamp-version.py: no version {version} in [{header}]")
    return before + table + changed + "".join(rest.partition("\n[")[1:])


def stamp(root, number):
    manifest = root / "Cargo.toml"
    text = "\n" + manifest.read_text(encoding="utf-8")
    workspace = tomllib.loads(text)["workspace"]
    shared = workspace["package"]["version"]
    edits = {manifest: restate(text, "workspace.package", shared, number)[1:]}
    versions = {}
    for path in sorted(path for member in workspace["members"] for path in root.glob(f"{member}/Cargo.toml")):
        text = "\n" + path.read_text(encoding="utf-8")
        package = tomllib.loads(text)["package"]
        version = package["version"]
        if isinstance(version, str):
            edits[path] = restate(text, "package", version, number)[1:]
        else:
            version = shared
        versions[package["name"]] = version, stamped(version, number)
    lock = root / "Cargo.lock"
    edits[lock] = update_lock(lock, versions)
    # Lumen is a standalone Cargo workspace with a separate lockfile.
    lumen = root / "apps/lumen/Cargo.toml"
    if lumen.exists():
        text = "\n" + lumen.read_text(encoding="utf-8")
        package = tomllib.loads(text)["package"]
        version = package["version"]
        edits[lumen] = restate(text, "package", version, number)[1:]
        lock = lumen.with_name("Cargo.lock")
        edits[lock] = update_lock(lock, {package["name"]: (version, stamped(version, number))})
    for path, text in edits.items():
        path.write_text(text, encoding="utf-8", newline="\n")
    print(f"stamped {len(edits)} files: Moonframe {stamped(shared, number)}")


def update_lock(lock, versions):
    blocks = lock.read_text(encoding="utf-8").split("\n[[package]]\n")
    for index, block in enumerate(blocks[1:], 1):
        name = re.match(r'name = "(.+)"', block)[1]
        if name in versions and "\nsource = " not in block:
            old, new = versions.pop(name)
            if f'\nversion = "{old}"' not in block:
                raise SystemExit(f"stamp-version.py: Cargo.lock is not at {name} {old}")
            blocks[index] = block.replace(f'\nversion = "{old}"', f'\nversion = "{new}"', 1)
    if versions:
        raise SystemExit(f"stamp-version.py: not in Cargo.lock: {', '.join(sorted(versions))}")
    return "\n[[package]]\n".join(blocks)


if __name__ == "__main__":
    if len(sys.argv) != 2 or not re.fullmatch(r"[1-9][0-9]*", sys.argv[1]):
        raise SystemExit("usage: stamp-version.py NUMBER")
    # The Windows installer's version holds 16 bits in each number.
    if int(sys.argv[1]) > 65535:
        raise SystemExit("stamp-version.py: past 65535, raise the versions' second number and start again")
    stamp(ROOT, sys.argv[1])
