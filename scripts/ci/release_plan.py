"""What a release of HEAD ships: Moonframe, when something of its own changed
since its last release; every app bundled on it, after each of those; each app
whose own files changed since it last went out, with the others or alone; and
each product whose own files changed since that product's. Only a release in
production counts: one that failed halfway leaves a tag, a draft or a beta, and
what it held is still to ship. A HEAD that a later release holds has nothing
left to.

    release_plan.py         `framework=true|false`, `bundled=true|false` for
                            every app on it, `apps=[...]` and `products=[...]`,
                            for GITHUB_OUTPUT
    release_plan.py apps    the newest Moonframe's tag, when it is of HEAD and
                            the apps bundled on it are still to release
    release_plan.py NAME    `due=true|false`, whether that app or product is
                            still to release, `framework=`, and `waits=`, the
                            merge for which an app can't go out before
                            Moonframe's next release, if any

A product also builds on the framework's crates, but does not follow their
every change: five more macOS packages a merge are more than the hosted
runners can take, so those reach it with its next change.
"""
from importlib.util import module_from_spec, spec_from_file_location
import json
import os
import re
import subprocess
import sys

from plan import RELEASED, ROOT, git_diff_files, has_commit, plan

# By its path, as website/tools has an apps.py too.
spec = spec_from_file_location("bundled_apps", ROOT / "scripts/release/apps.py")
bundled = module_from_spec(spec)
spec.loader.exec_module(bundled)


def last_release(prefixes, tags):
    """The newest of `tags` that is one of `prefixes` and three numbers."""
    versions = {tag: tuple(map(int, found.groups())) for prefix in prefixes for tag in tags
                if (found := re.fullmatch(re.escape(prefix) + r"(\d+)\.(\d+)\.(\d+)", tag))}
    return max(versions, key=versions.get, default=None)


def in_production():
    """The tags of GitHub's releases, less its drafts and betas."""
    return subprocess.check_output(
        [ROOT / "scripts/release/gh-api.sh", "--paginate",
         f"repos/{os.environ['GITHUB_REPOSITORY']}/releases?per_page=100",
         "--jq", ".[] | select((.draft or .prerelease) | not) | .tag_name"], text=True).split()


def unreleased(tag):
    """The files changed since `tag`, none when it holds HEAD already."""
    if has_commit(tag) and subprocess.run(["git", "merge-base", "--is-ancestor", "HEAD", tag], cwd=ROOT).returncode == 0:
        return []
    return git_diff_files(tag, "HEAD")


def inside(path, folders):
    return any(path.startswith(f"{folder}/") for folder in folders)


def releases(tags, changed):
    """What to release, after the releases `tags`. `changed(tag)` lists the
    files changed since `tag`."""
    def files(*prefixes):
        tag = last_release(prefixes, tags)
        return changed(tag) if tag else None

    released = {app["name"]: app["folder"] for app in bundled.apps()}
    apps = []
    for name, folder in released.items():
        since = files("apps-v", f"{name}-v")
        if since is None or any(inside(path, bundled.parts(ROOT / folder)) for path in since):
            apps.append(name)

    products = []
    for app in sorted(RELEASED):
        since = files(f"{app}-v")
        jobs = plan(None if since is None else [path for path in since if path.startswith(f"apps/{app}/")])
        if app in jobs["smoke"] or any(row["app"] == app for row in jobs["products"]):
            products.append(app)
    # A change to one bundled app alone is that app's release, and no reason for
    # Moonframe's. Nor are apps still on their way out after the last one.
    since = files("v")
    if since is not None:
        since = [path for path in since if not inside(path, released.values())]
    return bool(plan(since, release=True)["package"]), apps, products


def in_moonframe(path):
    """Whether `path` is of what an app finds in Moonframe as it runs: its
    components, or what its executable is made of. That embeds files of any
    kind (scripts, icons, SQL, guides), so all count but tests and what only
    describes a crate."""
    if not path.startswith(("app/", "crates/")):
        return False
    *folders, name = path.split("/")
    if name.startswith(("LICENSE", "README", "UPSTREAM")) or name.endswith(".snap"):
        return False
    return not ({"benches", "e2e", "tests"}.intersection(folders) or re.search(r"(^|_)(bench|tests?)\.rs$", name))


def waits_for(folders, merges):
    """The first of `merges`, each a name and the files it changed, that
    changed both the app made of `folders` and the Moonframe under it. The two
    were made for each other, and the app's checks can't tell: on the
    Moonframe before, it loads, and what needs the other half does nothing."""
    for name, files in merges:
        if any(inside(path, folders) for path in files) and \
                any(in_moonframe(path) and not inside(path, folders) for path in files):
            return name
    return None


def merges_since(tag):
    """What each merge to main since `tag` changed, the oldest first."""
    commits = subprocess.check_output(
        ["git", "rev-list", "--first-parent", "--reverse", f"{tag}..HEAD"], cwd=ROOT, text=True).split()
    for commit in commits:
        title = subprocess.check_output(["git", "log", "-1", "--format=%h %s", commit], cwd=ROOT, text=True).strip()
        yield title, git_diff_files(f"{commit}^1", commit) or []


def without_apps(tags):
    """The newest Moonframe of `tags`, when it was released from HEAD and its
    bundled apps are not out."""
    newest = last_release(["v"], tags)
    if newest is None or f"apps-{newest}" in tags:
        return None
    head, released = (subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{name}^{{commit}}"], cwd=ROOT,
                                     capture_output=True, text=True).stdout for name in ("HEAD", f"refs/tags/{newest}"))
    return newest if head == released else None


if __name__ == "__main__":
    tags = in_production()
    if sys.argv[1:] == ["apps"]:
        print(without_apps(tags) or "")
        sys.exit()
    framework, apps, products = releases(tags, unreleased)
    if len(sys.argv) > 1:
        print(f"due={json.dumps(sys.argv[1] in apps + products)}")
        folder = {app["name"]: app["folder"] for app in bundled.apps()}.get(sys.argv[1])
        moonframe = last_release(["v"], tags)
        waits = folder and moonframe and waits_for(bundled.parts(ROOT / folder), merges_since(moonframe))
        print(f"waits={waits or ''}")
    else:
        print(f"apps={json.dumps(apps, separators=(',', ':'))}")
        print(f"products={json.dumps(products, separators=(',', ':'))}")
        # A plan made again once Moonframe is out finds nothing new in it.
        print(f"bundled={json.dumps(framework or without_apps(tags) is not None)}")
    print(f"framework={json.dumps(framework)}")
