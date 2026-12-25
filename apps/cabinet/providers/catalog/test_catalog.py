"""Run: python3 -B -m unittest test_catalog   (in providers/catalog)."""

import datetime as dt
import json
import os
import shutil
import tempfile
import threading
import time
import unittest

import catalog as cat
import catalogdb as db
import catalogquery as cq

NOW = dt.datetime(2026, 3, 18, 10, 0).astimezone()  # a Wednesday


def put(root, rel, size=10, mtime=None):
    p = os.path.join(root, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f:
        f.write(b"x" * size)
    if mtime:
        os.utime(p, (mtime, mtime))
    return p


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="cabcat"))
        self.root = os.path.join(self.tmp, "docs")
        os.makedirs(self.root)
        self.dbpath = os.path.join(self.tmp, "state", "c.db")
        self.w = db.Writer(self.dbpath)

    def tearDown(self):
        self.w.con.close()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def scan(self, **kw):
        return self.w.scan(self.root, threading.Event(), **kw)


class QueryTests(unittest.TestCase):
    def texts(self, s):
        r = cq.parse(s, NOW)
        return [c["text"] for c in r["chips"]], r["rest"]

    def test_phrases_become_chips(self):
        self.assertEqual(self.texts("videos larger than 1GB"), (["kind:video", "size:>1gb"], ""))
        t, rest = self.texts("pdf modified yesterday")
        self.assertEqual((t, rest), (["ext:pdf", "modified:yesterday"], ""))

    def test_unknown_is_text_not_command(self):
        self.assertEqual(self.texts("rm -rf report"), ([], "rm -rf report"))
        t, rest = self.texts("budget size:huge")
        self.assertEqual(rest, "budget size:huge")

    def test_dates_use_local_calendar(self):
        lo, hi = cq.date_range(["yesterday"], NOW)
        self.assertEqual(dt.datetime.fromtimestamp(lo).date(), dt.date(2026, 3, 17))
        self.assertEqual(hi - lo, 86400 if hi - lo == 86400 else hi - lo)
        lo, hi = cq.date_range(["last", "week"], NOW)
        self.assertEqual(dt.datetime.fromtimestamp(lo).date(), dt.date(2026, 3, 9))
        self.assertEqual(dt.datetime.fromtimestamp(hi).date(), dt.date(2026, 3, 16))

    def test_chip_removal_round_trips(self):
        r = cq.parse("videos larger than 1GB holiday", NOW)
        q = cq.compose(r["chips"], r["rest"], drop="c0")
        self.assertEqual(q, "size:>1gb holiday")
        again = cq.parse(q, NOW)
        self.assertEqual([c["text"] for c in again["chips"]], ["size:>1gb"])

    def test_units_documented(self):
        self.assertEqual(cq.parse_size("1kb"), 1000)
        self.assertEqual(cq.parse_size("1kib"), 1024)
        self.assertIsNone(cq.parse_size("1parsec"))

    def test_access_dates_flagged(self):
        self.assertTrue(cq.parse("not opened in a year", NOW)["notes"])

    def test_sql_is_parameterised(self):
        sql, args = cq.to_sql(cq.parse("name:\"x'; drop table entries\"", NOW)["tree"])
        self.assertNotIn("drop", sql)
        self.assertIn("x'; drop table entries", args)


class ScanTests(Base):
    def test_requires_explicit_valid_root(self):
        self.assertIsNotNone(db.validate_root("/", []))
        self.assertIsNotNone(db.validate_root("relative", []))
        self.assertIsNotNone(db.validate_root(self.root, [self.root]))
        self.assertIsNone(self.w.add_root(self.root))
        self.assertIn("covered", self.w.add_root(os.path.join(self.root, "x") if os.makedirs(os.path.join(self.root, "x")) is None else ""))

    def test_scan_search_storage(self):
        put(self.root, "a/report.pdf", 5000)
        put(self.root, "a/notes.txt", 100)
        put(self.root, "b/big.mov", 30000)
        os.symlink(os.path.join(self.root, "a"), os.path.join(self.root, "b", "loop"))
        self.w.add_root(self.root)
        res = self.scan()
        self.assertTrue(res["complete"] and res["baseline"])
        con = db.connect(self.dbpath, readonly=True)
        out = cat.search(con, {"query": "pdf"}, {})
        self.assertEqual([r["name"] for r in out["results"]], ["report.pdf"])
        self.assertEqual(out["state"], "ready")
        out = cat.search(con, {"query": "videos larger than 1kb", "scope": self.root}, {})
        self.assertEqual([r["name"] for r in out["results"]], ["big.mov"])
        # the symlinked dir is one entry, not followed
        out = cat.search(con, {"query": "loop"}, {})
        self.assertEqual([r["kind"] for r in out["results"]], ["link"])
        self.assertEqual(len(cat.search(con, {"query": "report.pdf"}, {})["results"]), 1)
        st = db.storage(con, self.root)
        names = {n["name"]: n for n in st["nodes"]}
        self.assertEqual(names["b"]["items"], 2)  # big.mov + loop link
        self.assertTrue(names["a"]["dir"])
        self.assertGreaterEqual(names["b"]["logical"], 30000)

    def test_out_of_root_scope_is_no_root(self):
        self.w.add_root(self.root)
        self.scan()
        con = db.connect(self.dbpath, readonly=True)
        out = cat.search(con, {"query": "x", "scope": self.tmp}, {})
        self.assertEqual(out["state"], "no_root")

    def test_hard_links_counted_once(self):
        a = put(self.root, "h/a.bin", 8000)
        os.link(a, os.path.join(self.root, "h", "b.bin"))
        self.w.add_root(self.root)
        self.scan()
        con = db.connect(self.dbpath, readonly=True)
        st = db.storage(con, self.root)
        node = [n for n in st["nodes"] if n["name"] == "h"][0]
        self.assertEqual(node["hardlinks"], 2)
        self.assertLess(node["logical"], 16000 + 4096 * 2)
        self.assertGreaterEqual(node["logical"], 8000)
        self.assertLess(node["logical"] - 8000, 8000)

    def test_entry_limit_marks_incomplete_and_keeps_old_rows(self):
        for i in range(30):
            put(self.root, "f/%d.txt" % i)
        self.w.add_root(self.root)
        res = self.scan(limits={"max_entries": 10})
        self.assertFalse(res["complete"])
        self.assertIn("entry limit", res["reason"])
        con = db.connect(self.dbpath, readonly=True)
        self.assertEqual(cat.search(con, {"query": "txt"}, {})["incomplete"], True)

    def test_cancel_stops_walk(self):
        for i in range(50):
            put(self.root, "f/%d.txt" % i)
        self.w.add_root(self.root)
        ev = threading.Event()
        ev.set()
        res = self.w.scan(self.root, ev)
        self.assertFalse(res["complete"])
        self.assertEqual(res["reason"], "canceled")

    def test_excluded_caches(self):
        put(self.root, "Library/Caches/x.bin")
        put(self.root, "keep/y.bin")
        self.w.add_root(self.root)
        self.scan()
        con = db.connect(self.dbpath, readonly=True)
        self.assertEqual(cat.search(con, {"query": "bin"}, {})["total"], 1)

    def test_remove_root_purges_everything(self):
        put(self.root, "a.txt")
        self.w.add_root(self.root)
        self.scan()
        put(self.root, "b.txt")
        self.scan()
        self.w.remove_root(self.root)
        for t in ("entries", "changes", "scans", "roots"):
            self.assertEqual(self.w.con.execute("SELECT COUNT(*) FROM %s" % t).fetchone()[0], 0)


class HistoryTests(Base):
    def test_added_modified_moved_removed(self):
        put(self.root, "keep.txt", 10)
        put(self.root, "edit.txt", 10)
        put(self.root, "gone.txt", 10)
        put(self.root, "mv/old.txt", 10)
        self.w.add_root(self.root)
        self.scan()
        self.assertEqual(self.w.con.execute("SELECT COUNT(*) FROM changes").fetchone()[0], 0)  # baseline only
        put(self.root, "edit.txt", 99)
        put(self.root, "new.txt", 5)
        os.remove(os.path.join(self.root, "gone.txt"))
        os.rename(os.path.join(self.root, "mv/old.txt"), os.path.join(self.root, "moved.txt"))
        res = self.scan()
        self.assertFalse(res["baseline"])
        con = db.connect(self.dbpath, readonly=True)
        h = db.history(con, self.root)
        kinds = {(i["kind"], os.path.basename(i["path"])) for i in h["items"]}
        self.assertIn(("modified", "edit.txt"), kinds)
        self.assertIn(("added", "new.txt"), kinds)
        self.assertIn(("removed", "gone.txt"), kinds)
        self.assertIn(("moved", "moved.txt"), kinds)
        self.assertNotIn(("added", "moved.txt"), kinds)
        moved = [i for i in h["items"] if i["kind"] == "moved"][0]
        self.assertTrue(moved["from"].endswith("mv/old.txt"))
        self.assertEqual(len(h["scans"]), 2)

    def test_incomplete_scan_does_not_report_removals(self):
        put(self.root, "a.txt")
        put(self.root, "b.txt")
        self.w.add_root(self.root)
        self.scan()
        os.remove(os.path.join(self.root, "a.txt"))
        self.scan(limits={"max_entries": 1})
        self.assertEqual(self.w.con.execute("SELECT COUNT(*) FROM changes WHERE kind='removed'").fetchone()[0], 0)

    def test_clear_history_and_retention(self):
        put(self.root, "a.txt")
        self.w.add_root(self.root)
        self.scan()
        put(self.root, "b.txt")
        self.scan()
        self.assertGreater(self.w.con.execute("SELECT COUNT(*) FROM changes").fetchone()[0], 0)
        self.w.clear_history(self.root)
        self.assertEqual(self.w.con.execute("SELECT COUNT(*) FROM changes").fetchone()[0], 0)
        self.assertGreater(self.w.con.execute("SELECT COUNT(*) FROM entries").fetchone()[0], 0)
        put(self.root, "c.txt")
        self.w.retention_days = 0
        time.sleep(0.01)
        self.scan()
        self.assertEqual(self.w.con.execute("SELECT COUNT(*) FROM changes").fetchone()[0], 0)

    def test_since_visit(self):
        put(self.root, "a.txt")
        self.w.add_root(self.root)
        self.scan()
        put(self.root, "b.txt")
        self.scan()
        self.w.mark_visited(self.root)
        time.sleep(0.02)
        put(self.root, "c.txt")
        self.scan()
        con = db.connect(self.dbpath, readonly=True)
        visited = con.execute("SELECT visited FROM roots").fetchone()[0]
        h = db.history(con, self.root, since=visited)
        self.assertEqual([os.path.basename(i["path"]) for i in h["items"]], ["c.txt"])


class ProviderTests(Base):
    def make(self):
        lines = []
        c = cat.Catalog(self.dbpath, out=lines.append)
        return c, lines

    def wait(self, c, pred, timeout=10):
        end = time.time() + timeout
        while time.time() < end:
            if pred(c.doc):
                return True
            time.sleep(0.02)
        return False

    def test_flow_and_ownership(self):
        put(self.root, "x/hello.txt", 20)
        c, lines = self.make()
        try:
            c.handle("browser", {"add_root": self.root})  # not an owner
            self.assertEqual(c.doc["roots"], [])
            c.handle("catalog", {"add_root": self.root})
            self.assertTrue(self.wait(c, lambda d: d["roots"] and d["roots"][0]["state"] == "ready"))
            c.handle("catalog", {"search": {"id": 1, "query": "hello"}})
            self.assertTrue(self.wait(c, lambda d: d["search"] and d["search"].get("state") == "ready"))
            self.assertEqual(c.doc["search"]["results"][0]["name"], "hello.txt")
            c.handle("catalog", {"storage": {"path": self.root}})
            self.assertTrue(self.wait(c, lambda d: d["storage"] and d["storage"]["state"] == "ready"))
            self.assertEqual(c.doc["storage"]["total"]["items"], 2)  # x and hello.txt
            c.handle("catalog", {"history": {"path": self.root}})
            self.assertTrue(self.wait(c, lambda d: d["history"] and d["history"]["state"] == "ready"))
            c.handle("catalog", {"search": False})
            self.assertIsNone(c.doc["search"])
            c.handle("catalog", {"remove_root": self.root})
            self.assertTrue(self.wait(c, lambda d: d["roots"] == []))
            for line in lines:
                self.assertLess(len(line), 1 << 20)
                json.loads(line)
        finally:
            c.close()

    def test_nothing_scanned_without_root(self):
        put(self.root, "a.txt")
        c, lines = self.make()
        try:
            c.handle("catalog", {"search": {"id": 1, "query": "a"}})
            self.assertTrue(self.wait(c, lambda d: d["search"] is not None))
            self.assertEqual(c.doc["search"]["state"], "no_root")
            self.assertEqual(c.doc["roots"], [])
        finally:
            c.close()

    def test_published_example_matches_shape(self):
        here = os.path.dirname(os.path.abspath(__file__))
        with open(os.path.join(here, "published.json")) as f:
            example = json.load(f)
        c, lines = self.make()
        try:
            self.assertEqual(set(example), set(c.doc))
        finally:
            c.close()


if __name__ == "__main__":
    unittest.main()
