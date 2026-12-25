"""Private, versioned catalog database and the bounded walker for Cabinet.

One writer (the provider's writer thread) owns the write connection; readers
open their own read connections. Nothing is scanned unless a root was added
explicitly, and a scan stops at the entry, depth, time and device limits.
"""

import os
from pathlib import Path
import sqlite3
import stat as S
import time

from catalogquery import day_label, fmt_bytes, stamp

SCHEMA_VERSION = 1
DEFAULT_LIMITS = {"max_entries": 500000, "max_seconds": 600, "max_depth": 40}
DEFAULT_EXCLUDES = ["Library/Caches", "Library/Logs", ".cache", ".Trash", ".Spotlight-V100",
                    ".fseventsd", ".DocumentRevisions-V100", ".TemporaryItems", ".npm/_cacache"]
CHANGE_CAP_PER_SCAN = 20000
BATCH = 2000


def default_db_path():
    base = os.environ.get("XDG_CACHE_HOME") or os.path.join(os.path.expanduser("~"), ".cache")
    return os.environ.get("MOONFRAME_CATALOG_DB") or os.path.join(base, "moonframe", "cabinet-catalog.db")


def connect(path, readonly=False):
    if readonly:
        return sqlite3.connect(Path(path).absolute().as_uri() + "?mode=ro", uri=True, timeout=30, check_same_thread=False)
    os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
    con = sqlite3.connect(path, timeout=30, check_same_thread=False)
    os.chmod(path, 0o600)
    con.execute("PRAGMA journal_mode=WAL")
    if not readonly:
        con.execute("PRAGMA synchronous=NORMAL")
        migrate(con)
    return con


def migrate(con):
    v = con.execute("PRAGMA user_version").fetchone()[0]
    if v > SCHEMA_VERSION:
        raise RuntimeError("catalog database is from a newer version")
    if v < 1:
        con.executescript("""
        CREATE TABLE roots(path TEXT PRIMARY KEY, added REAL, state TEXT, scan INTEGER DEFAULT 0,
            scanned_at REAL, entries INTEGER DEFAULT 0, incomplete INTEGER DEFAULT 0, reason TEXT,
            visited REAL, excludes TEXT, max_entries INTEGER);
        CREATE TABLE entries(path TEXT PRIMARY KEY, root TEXT, parent TEXT, name TEXT, lname TEXT,
            ext TEXT, kind TEXT, size INTEGER, alloc INTEGER, counted INTEGER, nlink INTEGER,
            mtime REAL, btime REAL, atime REAL, dev INTEGER, ino INTEGER, scan INTEGER) WITHOUT ROWID;
        CREATE INDEX entries_root_scan ON entries(root, scan);
        CREATE INDEX entries_parent ON entries(parent);
        CREATE TABLE scans(id INTEGER PRIMARY KEY AUTOINCREMENT, root TEXT, started REAL, finished REAL,
            complete INTEGER, entries INTEGER, gap REAL, reason TEXT, overflow INTEGER DEFAULT 0);
        CREATE TABLE changes(id INTEGER PRIMARY KEY AUTOINCREMENT, root TEXT, scan INTEGER, at REAL,
            kind TEXT, path TEXT, from_path TEXT, size INTEGER, dir INTEGER);
        CREATE INDEX changes_root_at ON changes(root, at);
        """)
        con.execute("PRAGMA user_version=%d" % SCHEMA_VERSION)
        con.commit()


def range_of(path):
    p = path.rstrip("/")
    return p + "/", p + "0"


def validate_root(path, roots):
    """Error text for a path that may not become a root, else None."""
    if not isinstance(path, str) or not os.path.isabs(path):
        return "Choose an absolute folder."
    path = os.path.normpath(path)
    if not os.path.isdir(path) or os.path.islink(path):
        return "Not a folder (symlinks are not followed)."
    if path.count("/") < 2 and path != os.path.expanduser("~"):
        return "Too broad: choose a folder inside it."
    for r in roots:
        if path == r:
            return "Already indexed."
        if path.startswith(r.rstrip("/") + "/"):
            return "Already covered by the indexed folder " + r
        if r.startswith(path.rstrip("/") + "/"):
            return "Contains the indexed folder %s; remove that first." % r
    return None


def _excluded(path, root, excludes):
    rel = path[len(root):].lstrip("/")
    for e in excludes:
        if rel == e or rel.endswith("/" + e) or rel.startswith(e + "/"):
            return True
        if "/" not in e and os.path.basename(path) == e:
            return True
    return False


def walk(root, excludes, limits, cancel, pause=None, clock=time.monotonic):
    """Yields ('row', tuple) and ('denied', path); finishes with ('end', reason|None).

    Never follows directory symlinks, never crosses onto another device, and
    stops at the limits. `cancel` is a threading.Event. `pause()` may block.
    """
    start = clock()
    root_dev = os.lstat(root).st_dev
    stack = [(root, 0)]
    count = 0
    seen_links = set()
    while stack:
        d, depth = stack.pop()
        if cancel.is_set():
            yield ("end", "canceled"); return
        if pause:
            pause()
        try:
            it = os.scandir(d)
        except OSError:
            yield ("denied", d); continue
        with it:
            for de in it:
                if cancel.is_set():
                    yield ("end", "canceled"); return
                try:
                    st = de.stat(follow_symlinks=False)
                except OSError:
                    yield ("denied", de.path); continue
                mode = st.st_mode
                if S.S_ISLNK(mode):
                    kind = "link"
                elif S.S_ISDIR(mode):
                    kind = "dir"
                elif S.S_ISREG(mode):
                    kind = "file"
                else:
                    kind = "other"
                if kind == "dir" and (st.st_dev != root_dev or _excluded(de.path, root, excludes)):
                    continue
                if kind != "dir" and _excluded(de.path, root, excludes):
                    continue
                name = de.name
                ext = ""
                if kind == "file" and "." in name[1:]:
                    ext = name.rsplit(".", 1)[1].lower()
                elif kind == "dir" and name.endswith(".app"):
                    ext = "app"
                counted = 1
                if kind == "file" and st.st_nlink > 1:
                    key = (st.st_dev, st.st_ino)
                    if key in seen_links:
                        counted = 0
                    else:
                        seen_links.add(key)
                alloc = getattr(st, "st_blocks", 0) * 512 if kind in ("file", "dir") else 0
                size = st.st_size if kind != "other" else 0
                btime = getattr(st, "st_birthtime", st.st_ctime)
                yield ("row", (de.path, root, d, name, name.lower(), ext, kind, size, alloc, counted,
                               st.st_nlink, st.st_mtime, btime, st.st_atime, st.st_dev, st.st_ino))
                count += 1
                if count >= limits["max_entries"]:
                    yield ("end", "entry limit reached (%d)" % count); return
                if clock() - start > limits["max_seconds"]:
                    yield ("end", "time limit reached"); return
                if kind == "dir":
                    if depth + 1 > limits["max_depth"]:
                        yield ("denied", de.path)
                    else:
                        stack.append((de.path, depth + 1))
    yield ("end", None)


class Writer:
    """The single writer: scans, purges and history housekeeping."""

    def __init__(self, path, retention_days=30, max_changes=100000, clock=time.time):
        self.path = path
        self.con = connect(path)
        self.retention_days = retention_days
        self.max_changes = max_changes
        self.clock = clock

    def roots(self):
        cur = self.con.execute("SELECT path,state,scan,scanned_at,entries,incomplete,reason,visited,excludes,max_entries FROM roots ORDER BY path")
        return cur.fetchall()

    def add_root(self, path, excludes=None, max_entries=None):
        path = os.path.normpath(path)
        err = validate_root(path, [r[0] for r in self.roots()])
        if err:
            return err
        self.con.execute("INSERT INTO roots(path,added,state,excludes,max_entries) VALUES(?,?,?,?,?)",
                         (path, self.clock(), "new", "\n".join(excludes or []), max_entries))
        self.con.commit()
        return None

    def remove_root(self, path):
        """Purges the root's entries, history and scans."""
        for t in ("entries", "changes", "scans"):
            self.con.execute("DELETE FROM %s WHERE root=?" % t, (path,))
        self.con.execute("DELETE FROM roots WHERE path=?", (path,))
        self.con.commit()

    def clear_history(self, path):
        self.con.execute("DELETE FROM changes WHERE root=?", (path,))
        self.con.execute("DELETE FROM scans WHERE root=? AND id NOT IN (SELECT scan FROM roots WHERE path=?)", (path, path))
        self.con.commit()

    def mark_visited(self, path):
        self.con.execute("UPDATE roots SET visited=? WHERE path=?", (self.clock(), path))
        self.con.commit()

    def set_state(self, path, state):
        self.con.execute("UPDATE roots SET state=? WHERE path=?", (state, path))
        self.con.commit()

    def scan(self, root, cancel, progress=None, pause=None, limits=None, walker=walk):
        row = self.con.execute("SELECT excludes,max_entries,scan,scanned_at,incomplete FROM roots WHERE path=?", (root,)).fetchone()
        if not row:
            return None
        ex = [e for e in (row[0] or "").split("\n") if e] + DEFAULT_EXCLUDES
        lim = dict(DEFAULT_LIMITS)
        lim.update(limits or {})
        if row[1]:
            lim["max_entries"] = int(row[1])
        prev_scan, prev_at, prev_incomplete = row[2], row[3], row[4]
        baseline = prev_scan == 0 or prev_at is None
        now = self.clock()
        gap = None if baseline else now - prev_at
        cur = self.con.execute("INSERT INTO scans(root,started,complete,entries,gap) VALUES(?,?,0,0,?)", (root, now, gap))
        sid = cur.lastrowid
        self.con.execute("UPDATE roots SET state='scanning' WHERE path=?", (root,))
        self.con.commit()
        batch, total, denied, reason = [], 0, [], None
        added_inodes, changes, overflow = {}, [], 0

        def flush():
            nonlocal overflow
            if not batch:
                return
            old = {}
            paths = [r[0] for r in batch]
            for i in range(0, len(paths), 500):
                chunk = paths[i:i + 500]
                for o in self.con.execute("SELECT path,kind,size,mtime FROM entries WHERE path IN (%s)" % ",".join("?" * len(chunk)), chunk):
                    old[o[0]] = o
            for r in batch:
                o = old.get(r[0])
                what = None
                if o is None:
                    what = "added"
                    if len(added_inodes) < 50000:
                        added_inodes[(r[14], r[15])] = r[0]
                elif o[1] != r[6] or (r[6] != "dir" and (o[2] != r[7] or abs(o[3] - r[11]) > 0.001)):
                    what = "modified"
                if what and not baseline:
                    if len(changes) < CHANGE_CAP_PER_SCAN:
                        changes.append((root, sid, now, what, r[0], None, r[7], 1 if r[6] == "dir" else 0))
                    else:
                        overflow += 1
            self.con.executemany(
                "INSERT OR REPLACE INTO entries(path,root,parent,name,lname,ext,kind,size,alloc,counted,nlink,mtime,btime,atime,dev,ino,scan)"
                " VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)", [r[:1] + (r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8], r[9], r[10], r[11], r[12], r[13], r[14], r[15], sid) for r in batch])
            self.con.commit()
            batch.clear()

        for kind, val in walker(root, ex, lim, cancel, pause):
            if kind == "row":
                batch.append(val)
                total += 1
                if len(batch) >= BATCH:
                    flush()
                    if progress:
                        progress(root, total)
            elif kind == "denied":
                if len(denied) < 20:
                    denied.append(val)
            else:
                reason = val
        flush()
        complete = reason is None
        if not complete or denied:
            parts = [reason] if reason else []
            if denied:
                parts.append("%d folders unreadable%s" % (len(denied), " (permissions)"))
            reason_text = "; ".join(parts)
        else:
            reason_text = None
        removed = 0
        if complete:
            lo, hi = range_of(root)
            gone = self.con.execute("SELECT path,kind,size,dev,ino FROM entries WHERE path>=? AND path<? AND scan<>?", (lo, hi, sid)).fetchall()
            for p, k, sz, dev, ino in gone:
                if baseline:
                    break
                moved = added_inodes.get((dev, ino))
                if moved and moved != p:
                    ch = (root, sid, now, "moved", moved, p, sz, 1 if k == "dir" else 0)
                else:
                    ch = (root, sid, now, "removed", p, None, sz, 1 if k == "dir" else 0)
                if len(changes) < CHANGE_CAP_PER_SCAN:
                    changes.append(ch)
                else:
                    overflow += 1
            removed = len(gone)
            self.con.execute("DELETE FROM entries WHERE path>=? AND path<? AND scan<>?", (lo, hi, sid))
        # A moved row is also recorded as "added" above: keep the move only.
        moved_to = {c[4] for c in changes if c[3] == "moved"}
        changes = [c for c in changes if not (c[3] == "added" and c[4] in moved_to)]
        if changes:
            self.con.executemany("INSERT INTO changes(root,scan,at,kind,path,from_path,size,dir) VALUES(?,?,?,?,?,?,?,?)", changes)
        finished = self.clock()
        count = self.con.execute("SELECT COUNT(*) FROM entries WHERE path>=? AND path<?", range_of(root)).fetchone()[0]
        self.con.execute("UPDATE scans SET finished=?,complete=?,entries=?,reason=?,overflow=? WHERE id=?",
                         (finished, 1 if complete else 0, total, reason_text, overflow, sid))
        self.con.execute("UPDATE roots SET state=?,scan=?,scanned_at=?,entries=?,incomplete=?,reason=? WHERE path=?",
                         ("ready" if complete else "partial", sid, finished, count, 0 if complete and not denied else 1, reason_text, root))
        self.prune(root)
        self.con.commit()
        return {"scan": sid, "complete": complete, "entries": total, "removed": removed, "changes": len(changes), "reason": reason_text, "baseline": baseline}

    def prune(self, root):
        cutoff = self.clock() - self.retention_days * 86400
        self.con.execute("DELETE FROM changes WHERE root=? AND at<?", (root, cutoff))
        self.con.execute("DELETE FROM changes WHERE root=? AND id NOT IN (SELECT id FROM changes WHERE root=? ORDER BY id DESC LIMIT ?)",
                         (root, root, self.max_changes))
        self.con.execute("DELETE FROM scans WHERE root=? AND finished<? AND id NOT IN (SELECT scan FROM roots WHERE path=?)", (root, cutoff, root))


def root_for(con, path):
    for (r,) in con.execute("SELECT path FROM roots ORDER BY length(path) DESC"):
        if path == r or path.startswith(r.rstrip("/") + "/"):
            return r
    return None


def storage(con, path, limit=48):
    """Children of `path` ranked by allocated bytes, tiny ones aggregated."""
    L = len(path.rstrip("/"))
    lo, hi = range_of(path)
    rows = con.execute(
        "SELECT CASE WHEN instr(sub,'/')>0 THEN substr(sub,1,instr(sub,'/')-1) ELSE sub END AS child,"
        " SUM(size*counted), SUM(alloc*counted), COUNT(*), MAX(CASE WHEN kind='dir' OR instr(sub,'/')>0 THEN 1 ELSE 0 END),"
        " SUM(CASE WHEN nlink>1 AND kind='file' THEN 1 ELSE 0 END), SUM(CASE WHEN alloc*counted < size*counted THEN 1 ELSE 0 END)"
        " FROM (SELECT *, substr(path, ?) AS sub FROM entries WHERE path>=? AND path<?) GROUP BY child",
        (L + 2, lo, hi)).fetchall()
    nodes = [{"name": c, "path": path.rstrip("/") + "/" + c, "logical": lg or 0, "allocated": al or 0, "items": n - 1,
              "dir": bool(d), "hardlinks": hl or 0, "sparse": sp or 0,
              "allocated_label": fmt_bytes(al or 0), "logical_label": fmt_bytes(lg or 0)} for c, lg, al, n, d, hl, sp in rows]
    nodes.sort(key=lambda n: (-n["allocated"], n["name"]))
    total = {"logical": sum(n["logical"] for n in nodes), "allocated": sum(n["allocated"] for n in nodes),
             "items": sum(n["items"] + 1 for n in nodes)}
    total["allocated_label"] = fmt_bytes(total["allocated"])
    total["logical_label"] = fmt_bytes(total["logical"])
    top, rest = nodes[:limit], nodes[limit:]
    other = None
    if rest:
        other = {"count": len(rest), "logical": sum(n["logical"] for n in rest), "allocated": sum(n["allocated"] for n in rest)}
        other["allocated_label"] = fmt_bytes(other["allocated"])
    return {"path": path, "nodes": top, "other": other, "total": total}


def history(con, root, path=None, limit=300, since=None):
    q = "SELECT kind,path,from_path,size,dir,at,scan FROM changes WHERE root=?"
    args = [root]
    if path and path != root:
        lo, hi = range_of(path)
        q += " AND ((path>=? AND path<?) OR (from_path>=? AND from_path<?))"
        args += [lo, hi, lo, hi]
    if since:
        q += " AND at>?"
        args.append(since)
    q += " ORDER BY at DESC, id DESC LIMIT ?"
    args.append(limit + 1)
    rows = con.execute(q, args).fetchall()
    more = len(rows) > limit
    items = [{"kind": k, "path": p, "from": f, "size": s, "dir": bool(d), "at": at, "scan": sc,
              "at_label": stamp(at), "day": day_label(at), "size_label": fmt_bytes(s or 0)} for k, p, f, s, d, at, sc in rows[:limit]]
    scans = [{"id": i, "at": fin, "at_label": stamp(fin), "complete": bool(c), "entries": n, "gap": g, "reason": r, "overflow": ov}
             for i, fin, c, n, g, r, ov in con.execute(
                 "SELECT id,finished,complete,entries,gap,reason,overflow FROM scans WHERE root=? AND finished IS NOT NULL ORDER BY id DESC LIMIT 12", (root,))]
    return {"root": root, "items": items, "more": more, "scans": scans}
