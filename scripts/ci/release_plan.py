"""What a release of HEAD ships: Moonframe with the apps bundled on it, when
something in them changed since Moonframe's last release, and each product
whose own files changed since that product's.

Prints `framework=true|false` and `products=[...]` for GITHUB_OUTPUT. A
product also builds on the framework's crates, but does not follow their
every change: five more macOS packages a merge are more than the hosted
runners can take, so those reach it with its next change.
"""
import json
import re
import subprocess

from plan import PRODUCTS, ROOT, git_diff_files, plan


def last_release(prefix, tags):
    """The newest of `tags` that is `prefix` and three numbers."""
    versions = {tag: tuple(map(int, found.groups())) for tag in tags
                if (found := re.fullmatch(re.escape(prefix) + r"(\d+)\.(\d+)\.(\d+)", tag))}
    return max(versions, key=versions.get, default=None)


def releases(tags, changed):
    """`changed(tag)` lists the files changed since `tag`."""
    def files(prefix):
        tag = last_release(prefix, tags)
        return changed(tag) if tag else None

    products = []
    for app in sorted(PRODUCTS):
        since = files(f"{app}-v")
        jobs = plan(None if since is None else [path for path in since if path.startswith(f"apps/{app}/")])
        if app in jobs["smoke"] or any(row["app"] == app for row in jobs["products"]):
            products.append(app)
    return bool(plan(files("v"), release=True)["package"]), products


if __name__ == "__main__":
    listed = subprocess.check_output(["git", "tag", "--list"], cwd=ROOT, text=True).split()
    framework, products = releases(listed, lambda tag: git_diff_files(tag, "HEAD"))
    print(f"framework={json.dumps(framework)}")
    print(f"products={json.dumps(products, separators=(',', ':'))}")
