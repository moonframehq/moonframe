#!/usr/bin/env python3
"""Check capability dependency boundaries; --lint also builds each selection."""

import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def cargo(*args, capture=False):
    return subprocess.run(
        ["cargo", *args], cwd=ROOT, check=True, text=True,
        stdout=subprocess.PIPE if capture else None,
    ).stdout


def selection(feature, minimal=None):
    """Only `feature`; with none, `minimal`, as the starter has to name a renderer."""
    # Desktop forwards to an already selected renderer so Rune stays GPUI-free.
    chosen = f"{minimal},desktop" if feature == "desktop" and minimal else feature or minimal
    return ["--no-default-features", *(["--features", chosen] if chosen else [])]


def dependencies(package, feature):
    minimal = "gpui" if package == "moonframe-app" else None
    output = cargo(
        "tree", "--locked", "-p", package, *selection(feature, minimal),
        "--edges", "normal,build", "--prefix", "none", "--format", "{p}",
        capture=True,
    )
    return {line.split()[0] for line in output.splitlines() if line.strip()}


def check_moondata():
    # Check resolved features so an indirect dependency cannot opt the starter in.
    for enabled in (False, True):
        flags = ["--no-default-features", "--features", "moondata"] if enabled else []
        tree = cargo("tree", "--locked", "-p", "moonframe-app", *flags, "--edges", "normal",
                     "--prefix", "none", "--format", "{p}|{f}|", capture=True)
        features = {line.split()[0]: line.split("|")[1].split(",") for line in tree.splitlines()}
        for package in ("moonframe-app", "moonframe", "moonframe-providers", "moonframe-core"):
            assert ("moondata" in features[package]) == enabled, (package, features[package])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lint", action="store_true")
    parser.add_argument("--release", action="store_true", help="lint with the release profile")
    parser.add_argument("--shard", default="1/1", metavar="I/N",
                        help="with --lint, build only the I-th of N equal parts of the selections")
    args = parser.parse_args()
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1",
                                "--no-deps", capture=True))
    manifests = {package["name"]: package["features"] for package in metadata["packages"]}
    library, starter = manifests["moonframe"], manifests["moonframe-app"]
    # `launcher` makes the whole app one, which the starter is not.
    features = set(library) - {"default", "launcher"}
    # `gpui` and `rune` choose the renderer; `moonframe` is `gpui`'s dependency.
    starter_only = {"gpui", "moonframe", "pattern-capture", "patterns", "rune"}
    assert features == set(starter) - {"default"} - starter_only, "starter must forward every capability"
    rune_shared = set(manifests["moonframe-rune"]) - {"default", "ghostty", "sealed"}
    for name in features:
        expected = [f"moonframe/{name}"]
        if name in rune_shared:
            expected.append(f"moonframe-rune?/{name}")
        if name == "desktop":
            # Both renderers support a private helper. Do not enable GPUI in a Rune build.
            expected = ["moonframe?/desktop", "moonframe?/fs", "moonframe-rune?/desktop",
                        *(f"dep:moonframe-{dep}" for dep in ("audio", "core", "desktop", "fs", "providers"))]
        assert sorted(starter[name]) == sorted(expected), name
    # Off in the library, on in the starter: Ghostty needs Zig, and few apps
    # need a street map, LaTeX, live video or what long runs ask of the machine.
    opt_in = {"accounts", "agent-map", "agent-skill", "audio", "awake", "boards", "calendars", "chat-ui", "collections", "connections", "crash", "diagram", "diskmap", "displays", "dock", "documents", "env", "exec", "feeds", "files", "fs", "ghostty", "guard", "hotkey", "html", "http", "launchers", "location", "machine", "map", "math", "mcp-servers", "media", "memories", "messaging", "metrics", "msgvault", "notes", "parakeet", "past", "photo", "pi", "planner", "procs", "projects", "restart", "runs",
              "secrets", "share", "shared", "socket", "speech", "status-item", "storage", "tailscale", "tcp", "terminals", "tinyasr", "torrent", "tracks", "transcripts", "video", "voice", "web-view", "words"}
    expected_defaults = set(library["default"]) | opt_in | {"gpui"}
    assert set(starter["default"]) == expected_defaults, set(starter["default"]) ^ expected_defaults
    check_moondata()

    optional = {
        # keep-sorted start
        "accounts": "moonframe-accounts",
        "acp": "moonframe-acp",
        "agent-map": "moonframe-agent-map",
        "agent-skill": "moonframe-agent-skill",
        "audio": "moonframe-audio",
        "boards": "moonframe-boards",
        "calendars": "moonframe-calendars",
        "chat": "moonframe-chat",
        "collections": "moonframe-collections",
        "connections": "moonframe-connections",
        "diagram": "moonframe-diagram",
        "diskmap": "moonframe-diskmap",
        "docs": "moonframe-docs",
        "documents": "moonframe-documents",
        "env": "moonframe-env",
        "feeds": "moonframe-feeds",
        "forge": "moonframe-forge",
        "fs": "moonframe-fs",
        "git": "moonframe-git",
        "location": "moonframe-location",
        "mcp-servers": "moonframe-mcp-servers",
        "media": "moonframe-media",
        "memories": "moonframe-memories",
        "metrics": "moonframe-metrics",
        "msgvault": "moonframe-msgvault",
        "notes": "moonframe-notes",
        "past": "moonframe-past",
        "photo": "moonframe-photo",
        "pi": "moonframe-pi",
        "planner": "moonframe-planner",
        "procs": "moonframe-procs",
        "projects": "moonframe-projects",
        "runs": "moonframe-runs",
        "shell": "moonframe-shell",
        "speech": "moonframe-speech",
        "terminals": "moonframe-terminals",
        "torrent": "moonframe-torrent",
        "tracks": "moonframe-edit",
        "transcripts": "moonframe-transcripts",
        "usage": "moonframe-usage",
        "wasm": "wasmtime",
        # keep-sorted end
    }
    for feature in ["", "browser", "terminal", "alacritty", "ghostty", "herdr-core",
                    "map", "markdown", "prose", "updates"]:
        for package in ["moonframe", "moonframe-app"]:
            deps = dependencies(package, feature)
            terminal = feature in {"terminal", "alacritty", "ghostty"}
            assert ("moonframe-terminal" in deps) == terminal, (package, feature, "terminal")
            assert ("portable-pty" in deps) == terminal, (package, feature, "pty")
            if sys.platform in {"darwin", "win32"}:
                assert ("lb-wry" in deps) == (feature == "browser"), (package, feature, "browser")
            if feature != "browser":
                assert "lb-wry" not in deps and "objc2-web-kit" not in deps, (package, feature, "browser")
            assert ("libghostty-vt" in deps) == (feature == "ghostty"), (package, feature, "ghostty")
            if feature != "herdr-core":
                assert ("alacritty_terminal" in deps) == (feature == "alacritty"), (package, feature, "alacritty")
            for capability, dependency in optional.items():
                assert dependency not in deps, (package, feature, capability)
            if feature in {"", "browser", "terminal", "alacritty", "ghostty", "map", "markdown",
                           "prose", "updates"}:
                # HTTP only for the updater and the map's tiles and routes.
                for dependency in ["ureq", "rustls", "ring"]:
                    assert (dependency in deps) == (feature in {"map", "updates"}), (package, feature, dependency)
        print(f"ok: dependency boundaries ({feature or 'minimal'})", flush=True)

    if args.lint:
        # One package at a time: workspace feature unification would mask
        # missing cfg gates and accidentally enabled defaults.
        index, count = (int(part) for part in args.shard.split("/"))
        assert 1 <= index <= count, f"--shard {args.shard}: want I/N with 1 <= I <= N"
        for feature in ["", *sorted(features)][index - 1::count]:
            print(f"lint: {feature or 'minimal'}", flush=True)
            cargo("clippy", "--quiet", "--locked", "-p", "moonframe-app", "-p", "moonframe",
                  *(["--release"] if args.release else []),
                  "--all-targets", *selection(feature, "moonframe-app/gpui"), "--", "-D", "warnings")


if __name__ == "__main__":
    main()
