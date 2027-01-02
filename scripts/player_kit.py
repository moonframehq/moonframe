#!/usr/bin/env python3
"""The player's kit: what Simple exports Mac apps from (plans/moonframe-player.md).

    player_kit.py build OUT [--universal] [--binary PATH]... [--profile NAME]
    player_kit.py check         what the kit would hold, without compiling
    player_kit.py seal DIR      write kit.json again, once its executable is signed
    player_kit.py verify DIR    a kit as built: nothing missing, changed or added

A kit is the executable (crates/moonframe-player), its shell (apps/simple-player),
Simple's and the toolbox's styles, the components approved in the shell's manifest
with all they import, and kit.json, which names and hashes each file. `check`
holds it to that: no mod, no provider, no feature but FEATURES, no other file.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True

from sealed_luau import references
from sealed_plan import Plan, manifest

ROOT = Path(__file__).resolve().parent.parent
SHELL = "apps/simple-player"
# The layers a component comes from, the lowest first.
LAYERS = {"app": "app", "bundle/app": "apps/simple"}
EXECUTABLE = "moonframe-player"
# moonframe-player-kit's FORMAT, which a test compares.
FORMAT = 1
TARGETS = {"arm64": "aarch64-apple-darwin", "x86_64": "x86_64-apple-darwin"}
# What `moonframe` is built with for the player: `markdown` brings `syntax`, and
# `messaging` the icons of chat-ui. None adds a service or a request.
FEATURES = {"chat-ui-embeds", "chat-ui-messages", "markdown", "messaging", "prose", "sealed", "syntax"}
# What no feature of `moonframe` may bring in: agents, terminals, other code to
# run, and the web.
REFUSED = {
    # keep-sorted start
    "moonframe-accounts",
    "moonframe-acp",
    "moonframe-boards",
    "moonframe-chat",
    "moonframe-connections",
    "moonframe-forge",
    "moonframe-git",
    "moonframe-mux",
    "moonframe-scheduler",
    "moonframe-shell",
    "moonframe-terminal",
    "moonframe-updates",
    "wasmtime",
    "wry",
    # keep-sorted end
}


def cargo(*words):
    return subprocess.run(["cargo", *words], check=True, cwd=ROOT, stdout=subprocess.PIPE, text=True).stdout


def version(root=ROOT):
    return manifest(root / "Cargo.toml")["workspace"]["package"]["version"]


def plan(work, root=ROOT):
    """The sealed plan of the shell over layers that hold styles and components
    alone: Simple's own mods, and providers that always start, are not seen."""
    layers = {}
    for name, source in LAYERS.items():
        layers[name] = work / "layers" / name
        (layers[name] / "components").mkdir(parents=True)
        shutil.copy2(root / source / "style.luau", layers[name])
        for path in (root / source / "components").glob("*.luau"):
            shutil.copy2(path, layers[name] / "components")
    shutil.copy2(root / SHELL / "main.luau", layers["bundle/app"])
    # The shell has no [app], or it would be a profile to open; a plan needs one.
    text = (root / SHELL / "moonframe.toml").read_text(encoding="utf-8")
    (layers["bundle/app"] / "moonframe.toml").write_text(f'[app]\nname = "simple-player"\n\n{text}', encoding="utf-8")
    found = Plan(layers["app"], layers["bundle/app"], [])
    check_plan(found, root)
    return found


def check_plan(found, root=ROOT):
    """Refuses what a window on another computer could not use."""
    if found.entries["mods"] or found.chosen["providers"]:
        raise ValueError(f"the player ships no mods and no providers: {sorted(found.entries['mods'])}, "
                         f"{sorted(found.chosen['providers'])}")
    if extra := found.chosen["features"] - FEATURES:
        raise ValueError(f"a component needs {sorted(extra)}, which the player is built without")
    # The layers have no providers, so the plan cannot tell `app.chat` from a
    # key an app shares: scan for those of the repository.
    providers = {path.parent.name for source in LAYERS.values()
                 for path in (root / source).glob("providers/*/provider.toml")}
    for path in sorted(found.scanned):
        text = path.read_text(encoding="utf-8")
        # As the component library leaves a file out of a build without it.
        gate = text.partition("\n")[0].partition("-- feature: ")[2].strip()
        if gate and gate not in FEATURES:
            raise ValueError(f"{found.label(path)} needs the feature {gate}, which the player is built without")
        refs = references(text, providers)
        if refs.providers:
            raise ValueError(f"{found.label(path)} reads {sorted(refs.providers)}: no provider is in the player")


def inventory(found, root=ROOT):
    """Every file of a kit but the executable and kit.json, found apart from
    what staged them."""
    files = {"LICENSE", "app/style.luau", "bundle/app/style.luau", "bundle/app/main.luau",
             "bundle/app/moonframe.toml"}
    for name in found.chosen["components"]:
        layer = next(layer for layer, source in reversed(LAYERS.items())
                     if (root / source / "components" / f"{name}.luau").is_file())
        files.add(f"{layer}/components/{name}.luau")
    return files


def contents(folder):
    """Each file in `folder` but kit.json. A link would name what is outside."""
    files = {}
    for path in folder.rglob("*"):
        if path.is_symlink():
            raise ValueError(f"{path}: a kit holds no links")
        if path.is_file() and path != folder / "kit.json":
            files[path.relative_to(folder).as_posix()] = path
    return files


def differ(found, wanted, what):
    if found != wanted:
        raise ValueError(f"{what}: unexpected {sorted(found - wanted)}, missing {sorted(wanted - found)}")


def stage(found, kit, root=ROOT):
    """All but the executable."""
    found.stage(kit)
    shutil.copy2(root / "LICENSE", kit)
    differ(set(contents(kit)), inventory(found, root), "the kit's files")


def check_features():
    """The features Cargo resolves, as one dependency can turn on another's."""
    tree = cargo("tree", "--locked", "-p", EXECUTABLE, "--edges", "normal", "--target", "aarch64-apple-darwin",
                 "--prefix", "none", "--format", "{p}|{f}|")
    resolved = {}
    for line in filter(str.strip, tree.splitlines()):
        resolved.setdefault(line.split()[0], set()).update(filter(None, line.split("|")[1].split(",")))
    if extra := resolved["moonframe"] - FEATURES:
        raise ValueError(f"the player's moonframe has features it may not: {sorted(extra)}")
    if missing := FEATURES - resolved["moonframe"]:
        raise ValueError(f"the player's moonframe lacks {sorted(missing)}, which its components may need")
    if refused := REFUSED & resolved.keys():
        raise ValueError(f"the player may not be built with {sorted(refused)}")


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def architectures(binary):
    if sys.platform != "darwin":
        raise ValueError("a kit is built on a Mac")
    found = subprocess.run(["lipo", "-archs", str(binary)], check=True, stdout=subprocess.PIPE, text=True)
    return sorted(found.stdout.split())


def seal(kit, components=None, player=None, archs=None):
    """Writes kit.json: with no more than the folder, as the one there says."""
    path = kit / "kit.json"
    before = json.loads(path.read_text()) if components is None else {}
    files = contents(kit)
    if before:
        differ(set(files), set(before["files"]), "the kit's files")
    data = {
        "player": player or before["player"],
        "format": FORMAT,
        "architectures": archs or before["architectures"],
        "components": sorted(components) if components is not None else before["components"],
        "files": {name: digest(files[name]) for name in sorted(files)},
    }
    path.write_text(json.dumps(data, indent=2) + "\n")


def verify(kit):
    data = json.loads((kit / "kit.json").read_text())
    if data["format"] != FORMAT:
        raise ValueError(f"{kit}: format {data['format']}, not {FORMAT}")
    files = contents(kit)
    differ(set(files), set(data["files"]), "the kit's files")
    changed = [name for name, path in files.items() if digest(path) != data["files"][name]]
    if changed:
        raise ValueError(f"{kit}: changed since it was sealed: {sorted(changed)}")


def compile_player(targets, profile):
    """One executable for each target, built apart from Simple: in one build
    with it, Cargo would give both the features of either."""
    os.environ.setdefault("MACOSX_DEPLOYMENT_TARGET", "13.0")  # as Info.plist says
    binaries = []
    for target in targets:
        lines = cargo("build", "--locked", "--profile", profile, "-p", EXECUTABLE, "--target", target,
                      "--message-format=json-render-diagnostics").splitlines()
        found = [item["executable"] for item in map(json.loads, lines)
                 if item.get("reason") == "compiler-artifact" and item.get("executable")
                 and item["target"]["name"] == EXECUTABLE]
        if len(found) != 1:
            raise ValueError("Cargo did not report the player's executable")
        binaries.append(found[0])
    return binaries


def build(out, binaries, universal, profile):
    if sys.platform != "darwin":
        raise ValueError("a kit is built on a Mac")
    if out.exists() and any(out.iterdir()) and not (out / "kit.json").is_file():
        raise ValueError(f"{out} is there and is no kit")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".player-kit-", dir=out.parent) as work:
        work = Path(work)
        found = plan(work)
        kit = work / "kit"
        stage(found, kit)
        if not binaries:
            check_features()
            host = subprocess.run(["uname", "-m"], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()
            binaries = compile_player(TARGETS.values() if universal else [TARGETS[host]], profile)
        binary = kit / EXECUTABLE
        if len(binaries) > 1:
            subprocess.run(["lipo", "-create", *map(str, binaries), "-output", str(binary)], check=True)
        else:
            shutil.copy2(binaries[0], binary)
        binary.chmod(0o755)
        archs = architectures(binary)
        if universal and archs != sorted(TARGETS):
            raise ValueError(f"the player runs on {archs} alone")
        # One signed for another bundle does not run outside it.
        subprocess.run(["codesign", "--force", "--sign", "-", str(binary)], check=True, stderr=subprocess.DEVNULL)
        seal(kit, found.chosen["components"], version(), archs)
        verify(kit)
        if out.exists():
            shutil.rmtree(out)
        kit.rename(out)
    size = sum(path.stat().st_size for path in contents(out).values())
    print(f"player kit: {', '.join(archs)}; {len(found.chosen['components'])} components; executable "
          f"{(out / EXECUTABLE).stat().st_size:,} bytes of {size:,}", file=sys.stderr)
    print(out)


def check():
    check_features()
    with tempfile.TemporaryDirectory(prefix="player-kit-") as work:
        found = plan(Path(work))
        stage(found, Path(work) / "kit")
        print(f"player kit: {len(found.chosen['components'])} components, no mods, no providers, "
              f"features {', '.join(sorted(FEATURES))}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    what = parser.add_subparsers(dest="what", required=True)
    building = what.add_parser("build")
    building.add_argument("out", type=Path)
    building.add_argument("--universal", action="store_true", help="for both kinds of Mac, as a release is")
    building.add_argument("--binary", action="append", default=[], type=Path,
                          help="a player already built, instead of building one; each architecture's")
    building.add_argument("--profile", default="bundle", help="Cargo's, `bundle` by default")
    what.add_parser("check")
    for name in ("seal", "verify"):
        what.add_parser(name).add_argument("kit", type=Path)
    args = parser.parse_args()
    try:
        if args.what == "build":
            build(args.out.resolve(), args.binary, args.universal, args.profile)
        elif args.what == "check":
            check()
        elif args.what == "seal":
            seal(args.kit)
        else:
            verify(args.kit)
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        print(f"player kit: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
