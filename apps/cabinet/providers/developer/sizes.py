"""Dependency and build-output sizes: review candidates, never cleanup.

Only known folder names directly in the inspected folder, the repository root
and the inspected folder's immediate subfolders are measured, each by a walk
with an entry and a time cap that never follows symlinks or crosses devices.
"""

import os
import time

CANDIDATES = ("node_modules", "target", ".venv", "venv", "vendor", "Pods", "build", "dist",
              ".gradle", "DerivedData", ".next", ".build", "__pycache__")
MAX_ENTRIES = 200_000
MAX_SECONDS = 5.0
MAX_FOLDERS = 40


def label(size):
    value = float(size)
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if value < 1000 or unit == "TB":
            return f"{int(value)} B" if unit == "B" else f"{value:.1f} {unit}"
        value /= 1000
    return ""


def walk(top, budget):
    """(bytes, complete) of the files under `top`; `budget` = [entries left, deadline]."""
    try:
        device = os.lstat(top).st_dev
    except OSError:
        return 0, True
    total, stack, complete = 0, [top], True
    while stack:
        if budget[0] <= 0 or time.monotonic() > budget[1]:
            return total, False
        try:
            with os.scandir(stack.pop()) as it:
                for item in it:
                    budget[0] -= 1
                    if budget[0] < 0:
                        return total, False
                    try:
                        info = item.stat(follow_symlinks=False)
                    except OSError:
                        continue
                    if item.is_dir(follow_symlinks=False):
                        if info.st_dev == device:
                            stack.append(item.path)
                    else:
                        total += getattr(info, "st_blocks", 0) * 512 or info.st_size
        except OSError:
            complete = False
    return total, complete


def candidates(folder, root):
    """Candidate folders to measure, de-duplicated, each with its owning folder."""
    seen, out = set(), []
    places = [folder]
    if root and root != folder:
        places.append(root)
    try:
        with os.scandir(folder) as it:
            subs = sorted(e.path for e in it if e.is_dir(follow_symlinks=False) and e.name not in CANDIDATES
                          and not e.name.startswith("."))
        places += subs[:MAX_FOLDERS]
    except OSError:
        pass
    for place in places:
        for name in CANDIDATES:
            path = os.path.join(place, name)
            if path not in seen and os.path.isdir(path) and not os.path.islink(path):
                seen.add(path)
                out.append(path)
    return out


def measure(folder, root=None):
    budget = [MAX_ENTRIES, time.monotonic() + MAX_SECONDS]
    rows = []
    for path in candidates(folder, root):
        size, complete = walk(path, budget)
        rows.append({"path": path, "name": os.path.basename(path), "parent": os.path.dirname(path),
                     "bytes": size, "label": label(size), "partial": not complete})
    rows.sort(key=lambda r: -r["bytes"])
    return rows
