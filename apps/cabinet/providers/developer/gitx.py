"""Safe, bounded git and filesystem helpers for developer mode.

Nothing here runs project code: every git call disables the config hooks that
can execute programs (fsmonitor, pager, external diff, textconv, hooks), takes
no optional locks, never prompts and never writes. Output and time are capped.
"""

import os
import subprocess
import threading

TIMEOUT = 10
MAX_FILES = 500
MAX_BADGES = 2000
DIFF_BYTES = 64 * 1024
DIFF_LINES = 800
PREVIEW_BYTES = 16 * 1024

SAFE_CONFIG = [
    "-c", "core.fsmonitor=false",
    "-c", "core.hooksPath=/dev/null",
    "-c", "core.pager=cat",
    "-c", "core.untrackedCache=false",
    "-c", "diff.external=",
    "-c", "core.quotepath=false",
]


def environment():
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_OPTIONAL_LOCKS="0", GIT_TERMINAL_PROMPT="0", GIT_PAGER="cat",
               GIT_CONFIG_NOSYSTEM="1", LC_ALL="C")
    return env


def git(cwd, *args, limit=1_000_000, timeout=TIMEOUT):
    """(returncode, bytes, truncated) of `git ARGS` in `cwd`."""
    cmd = ["git", "--literal-pathspecs", *SAFE_CONFIG, *args]
    try:
        proc = subprocess.Popen(cmd, cwd=cwd, env=environment(), stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    except OSError:
        return 127, b"", False
    timer = threading.Timer(timeout, proc.kill)
    timer.start()
    try:
        data = proc.stdout.read(limit + 1)
        truncated = len(data) > limit
        if truncated:
            data = data[:limit]
            proc.kill()
        proc.wait()
        return proc.returncode, data, truncated
    finally:
        timer.cancel()
        proc.stdout.close()


def find_root(path):
    code, out, _ = git(path, "rev-parse", "--show-toplevel")
    if code != 0:
        return None
    return os.path.realpath(out.decode("utf-8", "replace").strip())


def parse_status(raw):
    """Parse `status --porcelain=v2 --branch -z` into (branch, files)."""
    branch = {"head": None, "oid": None, "upstream": None, "ahead": 0, "behind": 0}
    files = []
    parts = raw.decode("utf-8", "replace").split("\0")
    i = 0
    while i < len(parts):
        item = parts[i]
        i += 1
        if not item:
            continue
        if item.startswith("# branch.head "):
            branch["head"] = item[14:]
        elif item.startswith("# branch.oid "):
            branch["oid"] = item[13:]
        elif item.startswith("# branch.upstream "):
            branch["upstream"] = item[18:]
        elif item.startswith("# branch.ab "):
            ahead, behind = item[12:].split()
            branch["ahead"], branch["behind"] = int(ahead[1:]), int(behind[1:])
        elif item[0] == "1":
            f = item.split(" ", 8)
            files.append(entry(f[8], f[1]))
        elif item[0] == "2":
            f = item.split(" ", 9)
            files.append(entry(f[9], f[1], renamed_from=parts[i] if i < len(parts) else None))
            i += 1
        elif item[0] == "u":
            f = item.split(" ", 10)
            files.append(entry(f[10], "UU"))
        elif item[0] == "?":
            files.append(entry(item[2:], "??"))
        elif item[0] == "!":
            files.append(entry(item[2:], "!!"))
    return branch, files


def entry(path, xy, renamed_from=None):
    out = {"path": path, "xy": xy, "letter": letter(xy), "staged": xy[0] not in ".?!", "dir": path.endswith("/")}
    if renamed_from:
        out["from"] = renamed_from
    return out


def letter(xy):
    if xy == "??":
        return "?"
    if xy == "!!":
        return "!"
    if "U" in xy:
        return "U"
    for c in xy:
        if c in "MADRCT":
            return "M" if c == "T" else c
    return "M"


RANK = {"U": 6, "D": 5, "M": 4, "A": 3, "R": 3, "C": 3, "?": 2, "!": 1}


def badges(root, base, files):
    """Absolute path -> letter for the children of `base` that hold changes."""
    out = {}
    base = os.path.realpath(base)
    for f in files:
        full = os.path.join(root, f["path"].rstrip("/"))
        rel = os.path.relpath(full, base)
        if rel.startswith(".."):
            continue
        child = os.path.join(base, rel.split(os.sep)[0])
        mark = f["letter"]
        if child != full and mark not in "?!":
            mark = "M"  # a folder holding changes
        if RANK.get(mark, 0) > RANK.get(out.get(child), 0):
            out[child] = mark
        if len(out) >= MAX_BADGES:
            break
    return out


def status(root, show_ignored=False):
    args = ["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal",
            "--ignored=matching" if show_ignored else "--ignored=no"]
    code, out, _ = git(root, *args)
    if code != 0:
        return None, [], 0
    branch, files = parse_status(out)
    return branch, files[:MAX_FILES], len(files)


def worktrees(root):
    code, out, _ = git(root, "worktree", "list", "--porcelain", limit=64 * 1024)
    if code != 0:
        return []
    trees, cur = [], None
    for line in out.decode("utf-8", "replace").splitlines():
        if line.startswith("worktree "):
            cur = {"path": line[9:], "branch": None, "head": None, "bare": False,
                   "detached": False, "locked": False, "current": False}
            cur["current"] = os.path.realpath(cur["path"]) == os.path.realpath(root)
            trees.append(cur)
        elif cur is None:
            continue
        elif line.startswith("HEAD "):
            cur["head"] = line[5:13]
        elif line.startswith("branch "):
            cur["branch"] = line[7:].removeprefix("refs/heads/")
        elif line == "bare":
            cur["bare"] = True
        elif line == "detached":
            cur["detached"] = True
        elif line.startswith("locked"):
            cur["locked"] = True
    return trees[:50]


def inside(root, rel):
    """The absolute path of `rel` when it stays within `root` (symlinks resolved)."""
    if not rel or os.path.isabs(rel):
        return None
    full = os.path.realpath(os.path.join(root, rel))
    return full if full == root or full.startswith(root + os.sep) else None


def cut(text):
    lines = text.split("\n")
    if len(lines) > DIFF_LINES:
        return "\n".join(lines[:DIFF_LINES]), True
    return text, False


def diff(root, rel, untracked=False):
    """A bounded diff of `rel`: {path, text, truncated, binary}."""
    full = inside(root, rel)
    result = {"path": rel, "text": "", "truncated": False, "binary": False}
    if full is None:
        result["error"] = "outside repository"
        return result
    if untracked:
        return preview(result, full)
    code, out, truncated = git(root, "diff", "--no-ext-diff", "--no-textconv", "--no-color",
                               "HEAD", "--", rel, limit=DIFF_BYTES)
    if code != 0:
        code, out, truncated = git(root, "diff", "--no-ext-diff", "--no-textconv", "--no-color",
                                   "--cached", "--", rel, limit=DIFF_BYTES)
    text = out.decode("utf-8", "replace")
    result["binary"] = "Binary files" in text
    result["text"], more = cut(text)
    result["truncated"] = truncated or more
    return result


def preview(result, full):
    """An untracked file's head, as an all-added diff; folders and binaries only say so."""
    if os.path.isdir(full) or os.path.islink(full):
        result["text"] = "(folder or link: nothing to preview)"
        return result
    try:
        with open(full, "rb") as handle:
            data = handle.read(PREVIEW_BYTES + 1)
    except OSError as error:
        result["error"] = error.strerror or "unreadable"
        return result
    if b"\0" in data:
        result["binary"] = True
        return result
    result["truncated"] = len(data) > PREVIEW_BYTES
    text = data[:PREVIEW_BYTES].decode("utf-8", "replace")
    text, more = cut(text)
    result["truncated"] = result["truncated"] or more
    result["text"] = "\n".join("+" + line for line in text.split("\n"))
    return result


def is_ignored(root, rel):
    code, _, _ = git(root, "check-ignore", "-q", "--no-index", "--", rel)
    return code == 0
