"""Shared by the remote watcher and exporter. Only stat transcript sources."""

import hashlib
import os
import stat
import time

HOME = os.path.expanduser("~")
SINCE = time.time() - 365 * 24 * 60 * 60


def folder(variable, default, *rest):
    return os.path.join(os.environ.get(variable) or os.path.join(HOME, default), *rest)


ROOTS = {
    "claude": (folder("CLAUDE_CONFIG_DIR", ".claude", "projects"), 1),
    "codex": (folder("CODEX_HOME", ".codex", "sessions"), 3),
    "copilot": (folder("COPILOT_HOME", ".copilot", "session-state"), 1),
    "pi": (folder("PI_CODING_AGENT_DIR", ".pi/agent", "sessions"), 1),
    "gemini": (os.path.join(HOME, ".gemini", "tmp"), 2),
    "opencode": (folder("XDG_DATA_HOME", ".local/share", "opencode"), 0),
}


def wanted(app, name):
    if app == "opencode":
        return name in ("opencode.db", "opencode.db-wal")
    if app == "gemini":
        return name.startswith("session-") and name.endswith((".json", ".jsonl"))
    if app == "copilot":
        return name == "events.jsonl"
    return name.endswith(".jsonl") and (app != "codex" or name.startswith("rollout-"))


def snapshot(watch=None):
    """Arm each directory before listing it. Edits during export change the next snapshot."""
    entries = {}
    paths = {app: [] for app in ROOTS}

    def visit(app, folder, deep):
        if watch:
            watch(folder, True)
        try:
            with os.scandir(folder) as children:
                for child in children:
                    if deep and child.is_dir(follow_symlinks=False):
                        if app != "gemini" or deep != 1 or child.name == "chats":
                            visit(app, child.path, deep - 1)
                        continue
                    project = app == "gemini" and deep == 1 and child.name == ".project_root"
                    if not project and (deep or not wanted(app, child.name)):
                        continue
                    try:
                        if watch and child.is_file(follow_symlinks=False):
                            watch(child.path, False)
                        info = child.stat(follow_symlinks=False)
                    except FileNotFoundError:
                        continue
                    if not stat.S_ISREG(info.st_mode):
                        continue
                    if app != "opencode" and not project and info.st_mtime <= SINCE:
                        continue
                    if not watch and not project:
                        paths[app].append(os.path.relpath(child.path, ROOTS[app][0]).split(os.sep))
                    key = (app, child.path, info.st_dev, info.st_ino, info.st_size,
                           info.st_mtime_ns, info.st_ctime_ns)
                    entries[child.path] = hashlib.sha256(os.fsencode(repr(key))).hexdigest()
        except (FileNotFoundError, NotADirectoryError):
            return

    for app, (root, deep) in ROOTS.items():
        visit(app, root, deep)
    digest = hashlib.sha256("".join(sorted(entries.values())).encode()).hexdigest()
    return digest, entries, paths
