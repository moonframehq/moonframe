"""What a release of HEAD ships: Moonframe with the apps bundled on it, when
something in them changed since the last release of either, and each product
whose own files changed since that product's. Only a release in production
counts: one that failed halfway leaves a tag, a draft or a beta, and what it
held is still to ship.

Prints `framework=true|false` and `products=[...]` for GITHUB_OUTPUT. A
product also builds on the framework's crates, but does not follow their
every change: five more macOS packages a merge are more than the hosted
runners can take, so those reach it with its next change.
"""
import json
import os
import re
import subprocess

from plan import PRODUCTS, ROOT, git_diff_files, plan


def last_release(prefix, tags):
    """The newest of `tags` that is `prefix` and three numbers."""
    versions = {tag: tuple(map(int, found.groups())) for tag in tags
                if (found := re.fullmatch(re.escape(prefix) + r"(\d+)\.(\d+)\.(\d+)", tag))}
    return max(versions, key=versions.get, default=None)


def in_production():
    """The tags of GitHub's releases, less its drafts and betas."""
    return subprocess.check_output(
        [ROOT / "scripts/release/gh-api.sh", "--paginate",
         f"repos/{os.environ['GITHUB_REPOSITORY']}/releases?per_page=100",
         "--jq", ".[] | select((.draft or .prerelease) | not) | .tag_name"], text=True).split()


def releases(tags, changed):
    """What to release, after the releases `tags`. `changed(tag)` lists the
    files changed since `tag`."""
    def files(prefix):
        tag = last_release(prefix, tags)
        return changed(tag) if tag else None

    products = []
    for app in sorted(PRODUCTS):
        since = files(f"{app}-v")
        jobs = plan(None if since is None else [path for path in since if path.startswith(f"apps/{app}/")])
        if app in jobs["smoke"] or any(row["app"] == app for row in jobs["products"]):
            products.append(app)
    # The bundled apps go out after Moonframe, and may fail on their own.
    framework = any(plan(files(prefix), release=True)["package"] for prefix in ("v", "apps-v"))
    return framework, products


if __name__ == "__main__":
    framework, products = releases(in_production(), lambda tag: git_diff_files(tag, "HEAD"))
    print(f"framework={json.dumps(framework)}")
    print(f"products={json.dumps(products, separators=(',', ':'))}")
