#!/usr/bin/env python3
"""Opt-in Simple release checks. Run only against trusted builds."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
import tomllib


def pins(root):
    """Require the chat types and client to come from one immutable source."""
    manifest = tomllib.loads((root / "Cargo.toml").read_text())
    deps = manifest["workspace"]["dependencies"]
    packages = tomllib.loads((root / "Cargo.lock").read_text())["package"]
    client = deps["sheprd-client"]
    git, rev = client.get("git"), client.get("rev", "")
    if not git or not re.fullmatch("[0-9a-f]{40}", rev):
        raise ValueError("pin sheprd-client to a full Git revision")
    for key, name in (("herdr-chat-protocol", "sheprd-chat-protocol"),
                      ("sheprd-client", "sheprd-client")):
        dep = deps[key]
        if (dep.get("package", key), dep.get("git"), dep.get("rev")) != (name, git, rev):
            raise ValueError("pin the Sheprd client and chat protocol to the same commit")
        for alias, override in manifest.get("patch", {}).get(git, {}).items():
            if override.get("package", alias) == name and "path" in override:
                raise ValueError(f"remove local patches for {name} before releasing Simple")
        sources = [p.get("source") for p in packages if p["name"] == name]
        if sources != [f"git+{git}?rev={rev}#{rev}"]:
            raise ValueError(f"resolve {name} at the pinned commit in Cargo.lock without local patches")


def probe(program, args, home, request=None, *, disable=None):
    # Only the first snapshot is needed. Closing stdin early would cancel it.
    env = {"HOME": str(home), "PATH": "/usr/bin:/bin", "SHEPRD_PROVIDER_PROFILE": "simple",
           "XDG_CONFIG_HOME": str(home / "config"), "XDG_STATE_HOME": str(home / "state"),
           "XDG_CACHE_HOME": str(home / "cache"), "TMPDIR": str(home)}
    if disable:
        env[disable] = "1"
    with tempfile.TemporaryFile(dir=home) as output, subprocess.Popen(
        [program, *args], cwd=home, env=env, stdin=subprocess.PIPE,
        stdout=output, stderr=subprocess.DEVNULL
    ) as child:
        try:
            if request:
                child.stdin.write(json.dumps(request).encode() + b"\n")
                child.stdin.flush()
            if child.wait(timeout=15):
                raise ValueError(f"embedded helper failed {args[0]}")
        except BaseException:
            child.kill()
            raise
        if output.tell() > 4 * 1024 * 1024:
            raise ValueError("oversized helper response")
        output.seek(0)
        return json.load(output)


def bundle(program, resources):
    app = resources / "bundle/app"
    chat = tomllib.loads((app / "providers/chat/provider.toml").read_text())
    if (chat["settings"].get("models") != "settings-models"
            or not (app / "mods/settings-models/main.luau").is_file()):
        raise ValueError("missing Simple Models page or chat settings binding")
    if program.is_symlink() or not program.is_file():
        raise ValueError("Simple needs an embedded sheprd-acp built with the lumen feature")
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp).resolve()
        binary = program.resolve()

        def inventory(disable=None):
            report = probe(binary, ["agents", "--json"], home, disable=disable)
            return {entry["agent"] for entry in report["agents"]}

        enabled = inventory()
        external = enabled - {"lumen", "moltis"}
        if external == enabled:
            raise ValueError("embedded sheprd-acp does not offer Lumen")
        switches = ["SHEPRD_DISABLE_MOLTIS"]
        if "lumen" in enabled:
            switches.append("SHEPRD_DISABLE_LUMEN")
        if any(inventory(flag) != external for flag in switches) or inventory() != enabled:
            raise ValueError("embedded sheprd-acp failed Lumen host rollback and restoration")
        event = probe(binary, ["providers", "--json"], home,
                      {"version": 1, "profile": "simple", "op": "snapshot"})
        if event["version"] != 1 or event["event"] != "result":
            raise ValueError("embedded helper lacks the Models protocol")
        state = event["snapshot"]
        if state["profile"] != "simple" or state["providers"] != [] or state["default_choice"] is not None:
            raise ValueError("unexpected accounts or profile in fresh Simple settings")
        available = {item["kind"]: item for item in state["catalog"] if item["available"]}
        if "custom" not in available or not available.get("openai-codex", {}).get("supports_oauth"):
            raise ValueError("missing custom endpoint support or Codex login")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--pins", action="store_true")
    mode.add_argument("--bundle", type=Path, nargs=2, metavar=("HELPER", "RESOURCES"))
    args = parser.parse_args()
    try:
        if args.pins:
            pins(Path(__file__).resolve().parents[2])
        else:
            bundle(*args.bundle)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        raise SystemExit(f"Simple Lumen check failed: {error}") from None
