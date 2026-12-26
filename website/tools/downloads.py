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


def newest(releases):
    """The apps' releases in production, newest version first."""
    found = [(tuple(map(int, match[1].split("."))), match[1], set(release["assets"]))
             for release in releases if release["live"]
             and (match := re.fullmatch(r"apps-v(\d+\.\d+\.\d+)", release["tag"]))]
    return [(version, assets) for _, version, assets in sorted(found, key=lambda item: item[0], reverse=True)]


def redirects(apps, releases):
    found = newest(releases)
    if not found:
        raise SystemExit("No release of the apps is in production")
    yield f"/download/notes  {RELEASES}/tag/apps-v{found[0][0]}  302"
    for app in apps:
        for key, path in LATEST.items():
            if key in ("exe", "zip") and not app["windows"]:
                continue
            # The newest release that has the file: an app may be newer than all.
            url = RELEASES
            for version, assets in found:
                file = f"{app['title'].replace(' ', '-')}-{version}-{TARGETS[key]}"
                if file in assets:
                    url = f"{RELEASES}/download/apps-v{version}/{file}"
                    break
            yield f"/download/{app['name']}/{path}  {url}  302"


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
