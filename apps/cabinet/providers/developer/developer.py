"""Cabinet's developer mode, as `app.developer`.

Messages (JSON lines `{"message": ...}` on stdin):
  {"inspect": ABS_DIR}          status, branch, worktrees, badges for that folder
  "refresh"                     inspect again
  {"diff": REL_PATH}            a bounded diff of one changed file
  {"show_ignored": BOOL}        include ignored files in the status
  "sizes"                       measure dependency / build folders (explicit)
  {"open": {"path", "with"}}    "editor" | "terminal" | "reveal", argument-safe
  "clear"                       forget everything (the panel closed)

It is idle until asked: no timers, no watchers, no polling. It only runs git
(read-only, with code-running config disabled) and never project code.
"""

import json
import os
import queue
import subprocess
import sys
import threading

sys.dont_write_bytecode = True

import gitx  # noqa: E402
import sizes  # noqa: E402


def fresh():
    return {"state": "idle", "path": None, "root": None, "repo": False, "branch": None,
            "files": [], "total": 0, "counts": {}, "worktrees": [], "badges": {},
            "show_ignored": False, "diff": None, "sizes": None, "error": None, "opened": None}


def opener(kind, path):
    """The argv that opens `path` explicitly, or None. Never a shell string."""
    mac = sys.platform == "darwin"
    if kind == "editor":
        return ["open", "-t", "--", path] if mac else ["xdg-open", path]
    if kind == "terminal":
        folder = path if os.path.isdir(path) else os.path.dirname(path)
        return ["open", "-a", "Terminal", "--", folder] if mac else None
    if kind == "reveal":
        return ["open", "-R", "--", path] if mac else ["xdg-open", os.path.dirname(path)]
    return None


def launch(argv):
    proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, start_new_session=True)
    threading.Thread(target=proc.wait, daemon=True).start()


class Engine:
    def __init__(self, emit, launcher=launch):
        self.emit, self.launcher, self.state = emit, launcher, fresh()

    def publish(self):
        self.emit(self.state)

    def handle(self, msg):
        if msg == "clear":
            show = self.state["show_ignored"]
            self.state = fresh()
            self.state["show_ignored"] = show
        elif msg == "refresh":
            if self.state["path"]:
                self.inspect(self.state["path"])
            return self.publish()
        elif isinstance(msg, dict):
            if "inspect" in msg:
                self.inspect(msg["inspect"])
            elif "diff" in msg:
                self.diff(msg["diff"])
            elif "show_ignored" in msg:
                self.state["show_ignored"] = bool(msg["show_ignored"])
                if self.state["path"]:
                    self.inspect(self.state["path"], keep_diff=False)
            elif "open" in msg:
                self.open(msg["open"])
        elif msg == "sizes":
            self.measure()
        self.publish()

    def inspect(self, path, keep_diff=True):
        shown = self.state
        if not isinstance(path, str) or not os.path.isabs(path) or not os.path.isdir(path):
            self.state = fresh()
            self.state["show_ignored"] = shown["show_ignored"]
            self.state["error"] = "not a folder"
            return
        same = shown["path"] == path
        new = fresh()
        new.update(path=path, show_ignored=shown["show_ignored"], state="ready")
        root = gitx.find_root(path)
        if same:
            new["sizes"] = shown["sizes"]
        if root:
            branch, files, total = gitx.status(root, shown["show_ignored"])
            if branch is None:  # an empty list would read as a clean repository
                new["error"] = "Git could not inspect this repository safely."
                self.state = new
                return
            new.update(repo=True, root=root, branch=branch, files=files, total=total,
                       worktrees=gitx.worktrees(root), badges=gitx.badges(root, path, files))
            counts = {}
            for f in files:
                counts[f["letter"]] = counts.get(f["letter"], 0) + 1
            new["counts"] = counts
            if same and keep_diff and shown["diff"] and any(f["path"] == shown["diff"]["path"] for f in files):
                new["diff"] = shown["diff"]
        self.state = new

    def diff(self, rel):
        state = self.state
        if not state["root"] or not isinstance(rel, str):
            return
        match = next((f for f in state["files"] if f["path"] == rel), None)
        if match is None:
            state["diff"] = {"path": rel, "text": "", "truncated": False, "binary": False,
                             "error": "not a changed file"}
            return
        state["diff"] = gitx.diff(state["root"], rel.rstrip("/"), untracked=match["xy"] in ("??", "!!"))

    def measure(self):
        if self.state["path"]:
            self.state["sizes"] = sizes.measure(self.state["path"], self.state["root"])

    def open(self, spec):
        state = self.state
        base = state["root"] or state["path"]
        path = spec.get("path") if isinstance(spec, dict) else None
        if not base or not isinstance(path, str) or not os.path.isabs(path):
            state["opened"] = {"ok": False, "error": "no path"}
            return
        real = os.path.realpath(path)
        allowed = [os.path.realpath(base), os.path.realpath(state["path"])]
        if not any(real == a or real.startswith(a + os.sep) for a in allowed) or not os.path.exists(real):
            state["opened"] = {"ok": False, "error": "outside the inspected folder"}
            return
        argv = opener(spec.get("with"), real)
        if argv is None:
            state["opened"] = {"ok": False, "error": "unsupported action"}
            return
        try:
            self.launcher(argv)
            state["opened"] = {"ok": True, "path": real, "with": spec["with"]}
        except OSError as error:
            state["opened"] = {"ok": False, "error": error.strerror or "failed"}


def publish_line(state):
    print(json.dumps(state, separators=(",", ":")), flush=True)


def drain(first, pending):
    """Coalesce queued messages: only the newest inspect/diff counts, clear wins."""
    batch = [first]
    while True:
        try:
            batch.append(pending.get_nowait())
        except queue.Empty:
            break
    out = []
    for msg in batch:
        key = next(iter(msg)) if isinstance(msg, dict) and msg else msg
        if key in ("inspect", "diff"):
            out = [m for m in out if not (isinstance(m, dict) and key in m)]
        if msg == "clear":
            out = []
        out.append(msg)
    return out


def main():
    engine = Engine(publish_line)
    pending = queue.Queue()

    def work():
        while True:
            first = pending.get()
            if first is StopIteration:
                return
            for msg in drain(first, pending):
                try:
                    engine.handle(msg)
                except Exception as error:  # keep serving: report in the panel
                    engine.state["error"] = str(error)[:200]
                    engine.publish()

    threading.Thread(target=work, daemon=True).start()
    publish_line(engine.state)
    for line in sys.stdin:
        try:
            pending.put(json.loads(line)["message"])
        except (ValueError, KeyError):
            print(f"not a message: {line!r}", file=sys.stderr, flush=True)
    pending.put(StopIteration)
    for thread in threading.enumerate():
        if thread is not threading.current_thread() and thread.daemon:
            thread.join(timeout=2)


if __name__ == "__main__":
    main()
