#!/usr/bin/env python3
"""Print the redirects from /download/<app>/<system> to the newest release.

The deploy appends them to site/_redirects, so the pages link to addresses
that never change. See website/README.md.
"""

import json
import re
import subprocess
import sys

from apps import LATEST, PROJECT, TARGETS, WEB

RELEASES = f"https://github.com/{PROJECT}/releases"
FIELDS = ".[] | {tag: .tag_name, live: ((.draft or .prerelease) | not), assets: [.assets[].name]}"
# The products of apps/ released on their own, and what their files start with
# (release-product.yml).
PRODUCTS = {
    # keep-sorted start
    "moonbase": "Moonbase",
    "moonmail": "Moonmail",
    "moonmap": "Moonmap",
    "moonmux": "moonmux",
    "msgvault": "msgvault-moonframe",
    # keep-sorted end
}
# Moonmap's last release from its own repository, until it has one here.
MOONMAP = "https://github.com/moonframehq/moonmap/releases"


def newest(prefixes, releases):
    """The tag, version and files of the releases in production tagged one of
    `prefixes` and a version, newest first."""
    names = "|".join(map(re.escape, prefixes))
    found = [(tuple(map(int, match[1].split("."))), release["tag"], match[1], set(release["assets"]))
             for release in releases if release["live"]
             and (match := re.fullmatch(rf"(?:{names})(\d+\.\d+\.\d+)", release["tag"]))]
    return [(tag, version, assets) for _, tag, version, assets in sorted(found, key=lambda item: item[0], reverse=True)]


def lumen_redirects(releases):
    # One complete CLI release. Never mix archives with another tag's checksums.
    for tag, version, assets in newest(["lumen-v"], releases):
        files = {
            "amd64.deb": f"lumen-cli_{version}_amd64.deb",
            "arm64.deb": f"lumen-cli_{version}_arm64.deb",
            "linux-x64": f"Lumen-{version}-x86_64-unknown-linux-gnu.tar.gz",
            "linux-arm64": f"Lumen-{version}-aarch64-unknown-linux-gnu.tar.gz",
            "mac": f"Lumen-{version}-universal-apple-darwin.tar.gz",
        }
        if not {"SHA256SUMS", *files.values()} <= assets:
            continue
        yield f"/download/lumen/notes  {RELEASES}/tag/{tag}  302"
        for path, name in files.items():
            yield f"/download/lumen/{path}  {RELEASES}/download/{tag}/{name}  302"
        return


def redirects(apps, releases):
    releases = list(releases)
    if not newest(["apps-v"], releases):
        raise SystemExit("No release of the apps is in production")
    yield from lumen_redirects(releases)
    # Moonframe releases the bundled apps together, and one that changed alone on its own.
    sources = [(app["name"], ["apps-v", f"{app['name']}-v"], app["title"].replace(" ", "-"), app["windows"]) for app in apps]
    sources += [(name, [f"{name}-v"], stem, True) for name, stem in PRODUCTS.items()]
    for name, prefixes, stem, windows in sources:
        found = newest(prefixes, releases)
        notes = f"{RELEASES}/tag/{found[0][0]}" if found else RELEASES
        if name == "moonmap" and not found:
            notes = f"{MOONMAP}/tag/v1.0.1"
        yield f"/download/{name}/notes  {notes}  302"
        for key, path in LATEST.items():
            if key in ("exe", "zip") and not windows:
                continue
            # The newest release that has the file: an app may be newer than all.
            url = notes
            for tag, version, assets in found:
                file = f"{stem}-{version}-{TARGETS[key]}"
                if file in assets:
                    url = f"{RELEASES}/download/{tag}/{file}"
                    break
            if name == "moonmap" and not found:  # It has no installer.
                url = f"{MOONMAP}/download/v1.0.1/Moonmap-1.0.1-{TARGETS['zip' if key == 'exe' else key]}"
            yield f"/download/{name}/{path}  {url}  302"


def main():
    root = WEB.parent
    manifests = subprocess.check_output([sys.executable, root / "scripts/release/apps.py", "json"])
    answer = subprocess.check_output(
        [root / "scripts/release/gh-api.sh", "--paginate", f"repos/{PROJECT}/releases?per_page=100", "--jq", FIELDS],
        text=True)
    print("\n# The newest release of each app (website/tools/downloads.py).")
    print("\n".join(redirects(json.loads(manifests), map(json.loads, answer.splitlines()))))


if __name__ == "__main__":
    main()
