#!/usr/bin/env python3
"""Cabinet's opt-in local catalog: a process provider on the Python stdlib.

Reads `{"from":..,"message":..}` lines on stdin, publishes the whole `app.catalog`
document as one JSON line on stdout, and exits when stdin closes. It scans only
folders the user added, one at a time, on a background writer thread that
`cancel`, `remove_root` and exit stop. See provider.toml for the messages and
types.luau for what it publishes. `--query TEXT [--scope DIR]` answers one
search from the index and prints JSON, for agents and scripts.
"""

import json
import os
import queue
import sys
import threading
import time

import catalogdb as db
import catalogquery as cq

PAGE = 100
MAX_PAGE = 1000
OWNERS = ("catalog", "")  # who may add or remove roots, scan and clear history


class Catalog:
    def __init__(self, path=None, out=None, retention_days=30):
        self.path = path or db.default_db_path()
        self.out = out or (lambda line: (sys.stdout.write(line + "\n"), sys.stdout.flush()))
        self.lock = threading.Lock()
        self.doc = {"available": True, "version": db.SCHEMA_VERSION, "roots": [], "busy": None, "error": None,
                    "limits": dict(db.DEFAULT_LIMITS), "excludes": list(db.DEFAULT_EXCLUDES),
                    "search": None, "storage": None, "history": None}
        self.last_line = ""
        self.last_pub = 0.0
        self.tasks = queue.Queue()
        self.cancel = threading.Event()
        self.current = None
        self.queued = set()
        self.jobs = {}
        self.stop = threading.Event()
        self.writer = None
        self.retention_days = retention_days
        self.reader = None
        self.paused = False
        try:
            self.writer = db.Writer(self.path, retention_days=retention_days)
            self.writer.con.execute("UPDATE roots SET state='partial' WHERE state='scanning'")
            self.writer.con.commit()
            self.refresh_roots()
        except Exception as e:  # keep running with a reason
            self.doc["available"] = False
            self.doc["error"] = "catalog database unavailable: %s" % e
        self.thread = threading.Thread(target=self.writer_loop, daemon=True)
        self.thread.start()

    # ------------------------------------------------------------ publishing
    def publish(self, force=True, min_interval=0.0):
        with self.lock:
            now = time.monotonic()
            if not force and now - self.last_pub < min_interval:
                return
            line = json.dumps(self.doc, separators=(",", ":"), sort_keys=True)
            if line == self.last_line:
                return
            self.last_line, self.last_pub = line, now
            self.out(line)

    def refresh_roots(self):
        roots = []
        for path, state, scan, at, n, inc, reason, visited, _ex, mx in self.writer.roots():
            roots.append({"path": path, "state": state, "scan": scan, "scanned_at": at, "entries": n,
                          "incomplete": bool(inc), "reason": reason, "visited": visited,
                          "scanned_label": cq.stamp(at), "visited_label": cq.stamp(visited), "max_entries": mx})
        with self.lock:
            busy = self.doc["busy"]
            for r in roots:
                if busy and busy["root"] == r["path"]:
                    r["state"] = "paused" if self.paused else "scanning"
                    r["progress"] = busy["entries"]
                elif r["path"] in self.queued:
                    r["state"] = "queued"
            self.doc["roots"] = roots

    # ------------------------------------------------------------- messages
    def handle(self, sender, msg):
        if isinstance(msg, str):
            msg = {msg: True}
        if not isinstance(msg, dict) or not self.writer:
            return
        owner = sender in OWNERS
        if not owner:
            return
        if "add_root" in msg:
            self.tasks.put(("add", msg))
        if "rescan" in msg and owner:
            self.enqueue(msg["rescan"])
        if "remove_root" in msg and owner:
            self.enqueue_task(("purge", msg["remove_root"]))
        if "clear_history" in msg and owner:
            self.enqueue_task(("clear", msg["clear_history"]))
        if "seen" in msg and owner:
            self.enqueue_task(("seen", msg["seen"]))
        if msg.get("cancel") and owner:
            self.cancel.set()
        if "search" in msg:
            self.job("search", self.run_search, msg["search"])
        if "storage" in msg:
            self.job("storage", self.run_storage, msg["storage"])
        if "history" in msg:
            self.job("history", self.run_history, msg["history"])
        self.publish()

    def close(self):
        self.stop.set()
        self.cancel.set()
        self.tasks.put(("stop", None))
        self.thread.join(timeout=2)
        if self.writer and not self.thread.is_alive():
            self.writer.con.close()

    def enqueue(self, root):
        if root in self.queued:
            return
        self.queued.add(root)
        self.tasks.put(("scan", root))

    def enqueue_task(self, task):
        if task[0] == "purge" and self.current == task[1]:
            self.cancel.set()
        self.tasks.put(task)

    # ---------------------------------------------------------------- writer
    def writer_loop(self):
        while not self.stop.is_set():
            kind, root = self.tasks.get()
            if kind == "stop":
                break
            try:
                # Never share the SQLite writer connection with the input
                # thread, even for a read while marking a root as queued.
                if kind == "add":
                    msg = root
                    root = os.path.normpath(msg["add_root"])
                    err = self.writer.add_root(root, msg.get("excludes"), msg.get("max_entries"))
                    self.doc["error"] = err
                    if not err:
                        kind = "scan"
                if kind == "scan":
                    self.queued.discard(root)
                    self.cancel = threading.Event()
                    self.current = root
                    self.doc["busy"] = {"root": root, "entries": 0}
                    self.refresh_roots()
                    self.publish()
                    self.writer.scan(root, self.cancel, self.progress, self.pause)
                elif kind == "purge":
                    self.queued.discard(root)
                    self.writer.remove_root(root)
                elif kind == "clear":
                    self.writer.clear_history(root)
                elif kind == "seen":
                    self.writer.mark_visited(root)
            except Exception as e:
                self.doc["error"] = "%s failed: %s" % (kind, e)
            finally:
                self.current = None
                self.paused = False
                self.doc["busy"] = None
            self.refresh_roots()
            self.publish()
            for key in ("search", "storage", "history"):  # recompute what is shown from the new index
                req = self.doc.get(key)
                if req and req.get("request"):
                    self.job(key, getattr(self, "run_" + key), req["request"])

    def progress(self, root, n):
        self.doc["busy"] = {"root": root, "entries": n}
        self.refresh_roots()
        self.publish(force=False, min_interval=0.25)

    def pause(self):
        """Yield under system pressure: a busy machine makes the scan wait."""
        try:
            load = os.getloadavg()[0]
        except OSError:
            return
        limit = (os.cpu_count() or 2) * 2
        waited = 0
        while load > limit and waited < 30 and not self.cancel.is_set() and not self.stop.is_set():
            if not self.paused:
                self.paused = True
                self.refresh_roots()
                self.publish()
            time.sleep(0.5)
            waited += 0.5
            load = os.getloadavg()[0]
        if self.paused:
            self.paused = False
        time.sleep(0.0005)

    # ------------------------------------------------------------ read jobs
    def job(self, kind, fn, req):
        prev = self.jobs.get(kind)
        if prev:
            prev["cancel"].set()
            try:
                prev["con"].interrupt()
            except Exception:
                pass
        if not isinstance(req, dict):
            with self.lock:
                self.doc[kind] = None
            return
        con = db.connect(self.path, readonly=True)
        job = {"cancel": threading.Event(), "con": con, "seq": (prev["seq"] + 1) if prev else 1}
        self.jobs[kind] = job
        threading.Thread(target=self._run, args=(kind, fn, req, job), daemon=True).start()

    def _run(self, kind, fn, req, job):
        try:
            result = fn(job["con"], req, job)
        except Exception as e:
            if job["cancel"].is_set():
                return
            result = {"request": req, "error": str(e)[:200], "state": "error"}
        finally:
            job["con"].close()
        with self.lock:
            if job["cancel"].is_set() or self.jobs.get(kind) is not job:
                return
            self.doc[kind] = result
        self.publish()

    def partial(self, kind, job, value):
        if job["cancel"].is_set() or self.jobs.get(kind) is not job:
            return
        with self.lock:
            self.doc[kind] = value
        self.publish(force=False, min_interval=0.05)

    def run_search(self, con, req, job):
        return search(con, req, job, lambda v: self.partial("search", job, v))

    def run_storage(self, con, req, job):
        path = os.path.normpath(req.get("path") or "")
        root = db.root_for(con, path)
        if not root:
            return {"request": req, "path": path, "state": "no_root", "nodes": [], "other": None, "total": None}
        out = db.storage(con, path)
        out.update(request=req, root=root, state="ready", **coverage(con, [root]))
        out["notes"] = ["Sizes are allocated bytes (logical sizes alongside). Hard links are counted once. "
                        "Reclaimable space is an estimate: clones, snapshots and sparse files can make freeing less or more."]
        return out

    def run_history(self, con, req, job):
        path = os.path.normpath(req.get("path") or "")
        root = db.root_for(con, path)
        if not root:
            return {"request": req, "path": path, "state": "no_root", "items": [], "scans": []}
        since = None
        if req.get("since") == "visit":
            r = con.execute("SELECT visited FROM roots WHERE path=?", (root,)).fetchone()
            since = r[0] if r else None
        elif isinstance(req.get("since"), (int, float)):
            since = req["since"]
        out = db.history(con, root, path, min(int(req.get("limit") or 300), 1000), since)
        out.update(request=req, path=path, state="ready", since=since, **coverage(con, [root]))
        out["notes"] = ["Changes are found by comparing scans, not by an audit log: anything that happened and was undone "
                        "between two scans is missed. This is not a backup; nothing here can be restored."]
        return out


def coverage(con, roots):
    rows = []
    for r in roots:
        x = con.execute("SELECT scanned_at,incomplete,reason,state FROM roots WHERE path=?", (r,)).fetchone()
        if x:
            rows.append({"root": r, "scanned_at": x[0], "incomplete": bool(x[1]), "reason": x[2], "state": x[3]})
    return {"coverage": rows, "incomplete": any(c["incomplete"] or c["scanned_at"] is None for c in rows)}


def search(con, req, job, emit=None, now=None):
    text = req.get("query") or ""
    parsed = cq.parse(text, now)
    limit = max(1, min(int(req.get("limit") or PAGE), MAX_PAGE))
    scope = os.path.normpath(req["scope"]) if req.get("scope") else None
    roots = [r[0] for r in con.execute("SELECT path FROM roots ORDER BY path")]
    if scope:
        r = db.root_for(con, scope)
        roots = [r] if r else []
    base = {"id": req.get("id"), "request": req, "query": text, "chips": parsed["chips"], "rest": parsed["rest"],
            "notes": parsed["notes"], "scope": scope, "limit": limit}
    if not roots:
        return dict(base, state="no_root", results=[], total=0, more=False, **coverage(con, []))
    where, args = [], []
    sql = cq.to_sql(parsed["tree"])
    if sql:
        where.append(sql[0]); args += sql[1]
    if scope and scope not in roots:
        lo, hi = db.range_of(scope)
        where.append("e.path >= ? AND e.path < ?"); args += [lo, hi]
    elif len(roots) == 1:
        lo, hi = db.range_of(roots[0])
        where.append("e.path >= ? AND e.path < ?"); args += [lo, hi]
    if not sql and not scope:
        return dict(base, state="empty", results=[], total=0, more=False, **coverage(con, roots))
    w = " AND ".join(where) or "1"
    terms = [t.lower() for t in parsed["rest"].split() if not t.startswith("-")]
    rank, rargs = "ABS(0)", []
    if terms:
        rank = "CASE WHEN e.lname = ? THEN 0 WHEN instr(e.lname, ?) = 1 THEN 1 ELSE 2 END"
        rargs = [terms[0], terms[0]]
    cols = "e.path,e.name,e.parent,e.kind,e.ext,e.size,e.mtime,e.root"
    rows = con.execute("SELECT %s FROM entries e WHERE %s ORDER BY (%s), e.mtime DESC, e.path LIMIT ?" % (cols, w, rank),
                       args + rargs + [limit + 1]).fetchall()
    more = len(rows) > limit
    results = [{"path": p, "name": n, "parent": par, "kind": k, "ext": x, "size": s, "size_label": cq.fmt_bytes(s),
                "mtime": m, "mtime_label": cq.stamp(m), "dir": k == "dir", "root": r} for p, n, par, k, x, s, m, r in rows[:limit]]
    out = dict(base, state="counting", results=results, total=None, more=more, **coverage(con, roots))
    if emit:
        emit(out)
    cnt = con.execute("SELECT COUNT(*) FROM (SELECT 1 FROM entries e WHERE %s LIMIT 10001)" % w, args).fetchone()[0]
    out = dict(out, state="ready", total=min(cnt, 10000), total_capped=cnt > 10000)
    return out


def main():
    os.umask(0o077)
    argv = sys.argv[1:]
    if "--query" in argv:
        i = argv.index("--query")
        scope = argv[argv.index("--scope") + 1] if "--scope" in argv else None
        lim = int(argv[argv.index("--limit") + 1]) if "--limit" in argv else PAGE
        con = db.connect(db.default_db_path(), readonly=True)
        db.migrate(con)
        out = search(con, {"query": argv[i + 1], "scope": scope, "limit": lim}, {"cancel": threading.Event()})
        print(json.dumps(out, indent=2))
        return
    try:
        os.nice(10)
    except OSError:
        pass
    cat = Catalog()
    cat.publish()
    for line in sys.stdin:
        try:
            m = json.loads(line)
        except ValueError:
            continue
        if isinstance(m, dict):
            try:
                cat.handle(m.get("from", ""), m.get("message"))
            except Exception as e:
                cat.doc["error"] = str(e)[:200]
                cat.publish()
    cat.close()


if __name__ == "__main__":
    main()
