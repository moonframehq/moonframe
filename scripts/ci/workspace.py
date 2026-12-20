"""Which of the workspace's own crates an app builds, read from the manifests.

Cargo.lock lists every optional dependency of a workspace member, so it cannot
say which of Moonframe's capabilities an app turns on. This follows features
as Cargo does, without needing Cargo or a registry.
"""
from functools import cache
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parents[2]


@cache
def members():
    """Each local crate's name, with its manifest and folder: the members, and
    those outside the workspace that members depend on by path."""
    found = {}
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
    paths = [spec["path"] for spec in workspace["dependencies"].values()
             if isinstance(spec, dict) and "path" in spec]
    for pattern in [*workspace["members"], *paths]:
        for folder in ROOT.glob(pattern):
            if (folder / "Cargo.toml").is_file():
                manifest = tomllib.loads((folder / "Cargo.toml").read_text())
                found[manifest["package"]["name"]] = (manifest, folder)
    return found


def tables(manifest, dev):
    kinds = ["dependencies", "build-dependencies"] + (["dev-dependencies"] if dev else [])
    for scope in (manifest, *manifest.get("target", {}).values()):
        for kind in kinds:
            yield from scope.get(kind, {}).items()


def local_dependencies(manifest, dev):
    """(key, package, spec) for each dependency on another member."""
    shared = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["dependencies"]
    for key, spec in tables(manifest, dev):
        spec = spec if isinstance(spec, dict) else {}
        base = shared.get(key, {}) if spec.get("workspace") else {}
        base = base if isinstance(base, dict) else {}
        package = spec.get("package") or base.get("package") or key
        if package in members() and ("path" in spec or "path" in base):
            yield key, package, {
                "optional": spec.get("optional", False),
                "default": spec.get("default-features", False) or base.get("default-features", True)
                if spec.get("workspace") else spec.get("default-features", True),
                "features": [*base.get("features", []), *spec.get("features", [])],
            }


def expand(manifest, wanted):
    """The features `wanted` turns on, the optional dependencies they enable
    and the features they ask of dependencies."""
    declared = manifest.get("features", {})
    features, enabled, asked = set(), set(), {}
    pending = list(wanted)
    while pending:
        item = pending.pop()
        if item.startswith("dep:"):
            enabled.add(item[4:])
        elif "/" in item:
            dependency, feature = item.split("/", 1)
            if not dependency.endswith("?"):
                enabled.add(dependency)
                if dependency in declared:
                    pending.append(dependency)
            asked.setdefault(dependency.rstrip("?"), set()).add(feature)
        elif item not in features:
            features.add(item)
            # An optional dependency is a feature of the same name.
            pending.extend(declared.get(item, [f"dep:{item}"]))
    return enabled, asked


@cache
def builds(app):
    """Every member that apps/`app` builds, with all its own features on."""
    home = ROOT / "apps" / app
    own = {name for name, (_, folder) in members().items() if folder.is_relative_to(home)}
    wanted = {name: {"default", *members()[name][0].get("features", {})} for name in own}
    pending = set(own)
    while pending:
        name = pending.pop()
        manifest = members()[name][0]
        enabled, asked = expand(manifest, wanted[name])
        for key, package, spec in local_dependencies(manifest, dev=name in own):
            if spec["optional"] and key not in enabled:
                continue
            features = {*spec["features"], *asked.get(key, ()), *(["default"] if spec["default"] else [])}
            if package not in wanted or not features <= wanted[package]:
                wanted.setdefault(package, set()).update(features)
                pending.add(package)
    return set(wanted)
