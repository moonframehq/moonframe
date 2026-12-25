"""Typed query parsing for the Cabinet catalog.

`parse(text, now)` turns a search string into a predicate tree plus removable
chips; `to_sql(tree)` turns the tree into a parameterised WHERE clause over the
`entries` table. Unknown phrases are plain text (name substring), never
commands. Units: kb/mb/gb/tb are decimal (as Finder shows them), kib/mib/gib/
tib binary. Dates use the local calendar; weeks start on Monday.
"""

import datetime as dt
import re

UNITS = {
    "b": 1, "kb": 10**3, "mb": 10**6, "gb": 10**9, "tb": 10**12,
    "k": 10**3, "m": 10**6, "g": 10**9, "t": 10**12,
    "kib": 2**10, "mib": 2**20, "gib": 2**30, "tib": 2**40,
}
KINDS = {
    "image": "png jpg jpeg gif heic heif webp tiff tif bmp svg raw cr2 nef arw dng ico avif",
    "video": "mov mp4 m4v mkv avi webm wmv mpg mpeg mts flv",
    "audio": "mp3 m4a wav aac flac aiff ogg opus wma caf",
    "document": "pdf doc docx txt md rtf pages key numbers xls xlsx ppt pptx odt csv epub",
    "archive": "zip tar gz tgz bz2 xz 7z rar dmg iso pkg",
    "code": "rs py js ts tsx jsx go c h cpp hpp java kt swift rb sh luau lua toml json yaml yml html css sql",
}
KIND_EXTS = {k: v.split() for k, v in KINDS.items()}
KIND_WORDS = {
    "image": "image", "images": "image", "photo": "image", "photos": "image",
    "picture": "image", "pictures": "image", "video": "video", "videos": "video",
    "movie": "video", "movies": "video", "audio": "audio", "music": "audio",
    "song": "audio", "songs": "audio", "document": "document",
    "documents": "document", "doc": "document", "docs": "document",
    "archive": "archive", "archives": "archive", "code": "code",
    "folder": "folder", "folders": "folder", "directory": "folder",
    "directories": "folder", "app": "app", "apps": "app",
    "link": "link", "links": "link", "symlink": "link", "symlinks": "link",
}
ALL_KINDS = set(KIND_EXTS) | {"folder", "app", "link", "file", "other"}
KNOWN_EXTS = {e for v in KIND_EXTS.values() for e in v}
DATE_FIELDS = {
    "modified": "mtime", "changed": "mtime", "edited": "mtime", "updated": "mtime",
    "mtime": "mtime", "date": "mtime",
    "created": "btime", "added": "btime", "btime": "btime",
    "opened": "atime", "accessed": "atime", "used": "atime", "atime": "atime",
}
FIELD_ALIASES = {"type": "kind", "in": "root", "under": "root", "folder": "root",
                 "extension": "ext", "filename": "name"}
FIELD_NAMES = {"name", "ext", "kind", "size", "root", "path"} | set(DATE_FIELDS)
SIZE_RE = re.compile(r"^([0-9]*\.?[0-9]+)\s*([a-z]*)$")
CMP_WORDS = {
    "larger": ">", "bigger": ">", "greater": ">", "over": ">", "above": ">",
    "smaller": "<", "less": "<", "under": "<", "below": "<",
}


def tokenize(text):
    out = []
    for m in re.finditer(r'(-?[A-Za-z]+:)?"([^"]*)"|(\S+)', text):
        if m.group(3) is not None:
            out.append(m.group(3))
        else:
            out.append((m.group(1) or "") + m.group(2))
    return out


def parse_size(text):
    m = SIZE_RE.match(text.strip().lower())
    if not m:
        return None
    unit = m.group(2) or "b"
    if unit not in UNITS:
        return None
    return int(float(m.group(1)) * UNITS[unit])


def fmt_bytes(n):
    n = float(n)
    for u in ("B", "KB", "MB", "GB", "TB"):
        if n < 1000 or u == "TB":
            return ("%d %s" % (n, u)) if u == "B" else ("%.1f %s" % (n, u))
        n /= 1000
    return "?"


def stamp(ts, now=None):
    """Local label for an epoch time: 'Today 10:02', 'Yesterday 09:15', 'Mar 14 2026'."""
    if ts is None:
        return ""
    t = dt.datetime.fromtimestamp(ts)
    today = (now or dt.datetime.now()).date()
    if t.date() == today:
        return "Today " + t.strftime("%H:%M")
    if t.date() == today - dt.timedelta(days=1):
        return "Yesterday " + t.strftime("%H:%M")
    return t.strftime("%b %-d %Y")


def day_label(ts, now=None):
    if ts is None:
        return ""
    t = dt.datetime.fromtimestamp(ts).date()
    today = (now or dt.datetime.now()).date()
    if t == today:
        return "Today"
    if t == today - dt.timedelta(days=1):
        return "Yesterday"
    return t.strftime("%A, %b %-d")


def _day(d):
    return dt.datetime.combine(d, dt.time.min).astimezone().timestamp()


def _add_months(d, n):
    y, m = divmod(d.year * 12 + d.month - 1 + n, 12)
    return dt.date(y, m + 1, 1)


def date_range(words, now):
    """[lo, hi) epoch seconds for a phrase (list of lowercase words) or None."""
    today = now.date()
    p = " ".join(words)
    if p == "today":
        return _day(today), _day(today + dt.timedelta(days=1))
    if p == "yesterday":
        return _day(today - dt.timedelta(days=1)), _day(today)
    monday = today - dt.timedelta(days=today.weekday())
    if p in ("this week",):
        return _day(monday), _day(monday + dt.timedelta(days=7))
    if p in ("last week",):
        return _day(monday - dt.timedelta(days=7)), _day(monday)
    first = today.replace(day=1)
    if p == "this month":
        return _day(first), _day(_add_months(first, 1))
    if p == "last month":
        return _day(_add_months(first, -1)), _day(first)
    if p == "this year":
        return _day(dt.date(today.year, 1, 1)), _day(dt.date(today.year + 1, 1, 1))
    if p == "last year":
        return _day(dt.date(today.year - 1, 1, 1)), _day(dt.date(today.year, 1, 1))
    m = re.match(r"^(?:last|past) (\d+) (day|week|month|year)s?$", p)
    if m:
        return _ago(now, int(m.group(1)), m.group(2)), _day(today + dt.timedelta(days=1))
    if re.match(r"^\d{4}-\d{2}-\d{2}$", p):
        try:
            d = dt.date.fromisoformat(p)
        except ValueError:
            return None
        return _day(d), _day(d + dt.timedelta(days=1))
    if re.match(r"^\d{4}-\d{2}$", p):
        y, mo = int(p[:4]), int(p[5:])
        if 1 <= mo <= 12:
            s = dt.date(y, mo, 1)
            return _day(s), _day(_add_months(s, 1))
    if re.match(r"^\d{4}$", p):
        y = int(p)
        return _day(dt.date(y, 1, 1)), _day(dt.date(y + 1, 1, 1))
    return None


def _ago(now, n, unit):
    days = {"day": 1, "week": 7, "month": 30, "year": 365}[unit] * n
    return _day(now.date() - dt.timedelta(days=days))


def _chip(chips, field, label, text):
    chips.append({"id": "c%d" % len(chips), "field": field, "label": label, "text": text})


def parse(text, now=None):
    """Returns {tree, chips, rest, notes}. `rest` is the unrecognised text."""
    now = now or dt.datetime.now().astimezone()
    toks = tokenize(text or "")
    leaves, chips, rest, notes = [], [], [], []
    i = 0

    def leaf(field, cmp, value, label, canon, neg=False):
        node = {"field": field, "cmp": cmp, "value": value}
        leaves.append({"op": "not", "arg": node} if neg else node)
        _chip(chips, field, ("not " if neg else "") + label, ("-" if neg else "") + canon)

    def date_leaf(field, lo, hi, label, canon, neg=False):
        node = {"op": "and", "args": [{"field": field, "cmp": ">=", "value": lo},
                                     {"field": field, "cmp": "<", "value": hi}]}
        leaves.append({"op": "not", "arg": node} if neg else node)
        _chip(chips, field, ("not " if neg else "") + label, ("-" if neg else "") + canon)
        if field == "atime":
            notes.append("Access dates are often not updated by the system; treat them as approximate.")

    while i < len(toks):
        raw = toks[i]
        neg = raw.startswith("-") and len(raw) > 1
        tok = raw[1:] if neg else raw
        low = tok.lower()
        m = re.match(r"^([a-z]+):(.*)$", low)
        if m and (FIELD_ALIASES.get(m.group(1), m.group(1)) in FIELD_NAMES):
            field = FIELD_ALIASES.get(m.group(1), m.group(1))
            val = tok.split(":", 1)[1]
            if val == "":
                rest.append(raw); i += 1; continue
            lv = val.lower()
            if field == "name":
                leaf("name", "contains", lv, "name: " + val, "name:" + _q(val), neg)
            elif field == "ext":
                lv = lv.lstrip(".")
                leaf("ext", "=", lv, "." + lv, "ext:" + lv, neg)
            elif field == "kind":
                lv = KIND_WORDS.get(lv, lv)
                if lv in ALL_KINDS:
                    leaf("kind", "=", lv, lv, "kind:" + lv, neg)
                else:
                    rest.append(raw)
            elif field == "size":
                mm = re.match(r"^(>=|<=|>|<|=)?(.+)$", lv)
                n = parse_size(mm.group(2))
                if n is None:
                    rest.append(raw)
                else:
                    c = mm.group(1) or "="
                    leaf("size", c, n, "size %s %s" % (c, fmt_bytes(n)), "size:%s%s" % (c, mm.group(2)), neg)
            elif field in ("root", "path"):
                leaf(field, "prefix" if field == "root" else "contains", val, field + ": " + val,
                     field + ":" + _q(val), neg)
            else:  # date field
                col = DATE_FIELDS[field]
                rng = date_range(lv.split("_"), now)
                mm = re.match(r"^(>=|<=|>|<)(\d{4}-\d{2}-\d{2})$", lv)
                if mm:
                    d = dt.date.fromisoformat(mm.group(2))
                    lo, hi = _day(d), _day(d + dt.timedelta(days=1))
                    if mm.group(1) in (">", ">="):
                        date_leaf(col, lo if mm.group(1) == ">=" else hi, 4102444800, "%s after %s" % (field, mm.group(2)), "%s:%s" % (field, lv), neg)
                    else:
                        date_leaf(col, 0, lo if mm.group(1) == "<" else hi, "%s before %s" % (field, mm.group(2)), "%s:%s" % (field, lv), neg)
                elif rng:
                    date_leaf(col, rng[0], rng[1], "%s %s" % (field, lv.replace("_", " ")), "%s:%s" % (field, lv), neg)
                else:
                    rest.append(raw)
            i += 1
            continue
        # natural phrases
        nxt = [t.lower() for t in toks[i + 1:i + 5]]
        if (low in CMP_WORDS and nxt[:1] == ["than"]) or (low == "at" and nxt[:1] in (["least"], ["most"])):
            c = (">=" if nxt[0] == "least" else "<=") if low == "at" else CMP_WORDS[low]
            off = 1
            size_toks = toks[i + 1 + off:i + 3 + off]
            n, used = None, 0
            if len(size_toks) > 1 and size_toks[1].lower() in UNITS:
                n, used = parse_size(size_toks[0] + size_toks[1]), 2
            elif size_toks:
                n, used = parse_size(size_toks[0]), 1
            if n is not None:
                leaf("size", c, n, "size %s %s" % (c, fmt_bytes(n)), "size:%s%s" % (c, _compact(n)), neg)
                i += 1 + off + used
                continue
        if low in ("older", "newer") and nxt[:1] == ["than"] and len(toks) > i + 3:
            n_word, unit = toks[i + 2].lower(), toks[i + 3].lower().rstrip("s")
            if n_word.isdigit() and unit in ("day", "week", "month", "year"):
                cut = _ago(now, int(n_word), unit)
                if low == "older":
                    date_leaf("mtime", 0, cut, "modified over %s %s ago" % (n_word, unit), "modified:<" + _iso(cut), neg)
                else:
                    date_leaf("mtime", cut, 4102444800, "modified within %s %s" % (n_word, unit),
                              "modified:last_%s_%ss" % (n_word, unit), neg)
                i += 4
                continue
        if low in ("not", "never") and nxt[:1] in (["opened"], ["accessed"], ["used"]) and nxt[1:2] == ["in"]:
            # "not opened in a year" / "not opened in 2 years"
            j = i + 3
            words = [t.lower() for t in toks[j:j + 2]]
            n, unit = 1, None
            if words[:1] in (["a"], ["an"], ["one"]) and len(words) > 1:
                unit = words[1].rstrip("s")
            elif words[:1] and words[0].isdigit() and len(words) > 1:
                n, unit = int(words[0]), words[1].rstrip("s")
            if unit in ("day", "week", "month", "year"):
                cut = _ago(now, n, unit)
                date_leaf("atime", 0, cut, "not opened in %d %s%s" % (n, unit, "" if n == 1 else "s"),
                          "opened:<" + _iso(cut))
                i = j + 2
                continue
        if low in DATE_FIELDS:
            for span in (3, 2, 1):
                rng = date_range([t.lower() for t in toks[i + 1:i + 1 + span]], now)
                if rng:
                    date_leaf(DATE_FIELDS[low], rng[0], rng[1], "%s %s" % (low, " ".join(toks[i + 1:i + 1 + span]).lower()),
                              "%s:%s" % (low, "_".join(t.lower() for t in toks[i + 1:i + 1 + span])), neg)
                    i += 1 + span
                    break
            else:
                rest.append(raw); i += 1
            continue
        if low in ("today", "yesterday"):
            rng = date_range([low], now)
            date_leaf("mtime", rng[0], rng[1], "modified " + low, "modified:" + low, neg)
            i += 1
            continue
        if low in KIND_WORDS:
            k = KIND_WORDS[low]
            leaf("kind", "=", k, k, "kind:" + k, neg)
            i += 1
            continue
        bare = low.lstrip(".")
        if bare in KNOWN_EXTS and (low.startswith(".") or len(bare) >= 2):
            leaf("ext", "=", bare, "." + bare, "ext:" + bare, neg)
            i += 1
            continue
        rest.append(raw)
        i += 1
    for r in rest:
        neg = r.startswith("-") and len(r) > 1
        term = (r[1:] if neg else r).lower()
        node = {"field": "name", "cmp": "contains", "value": term}
        leaves.append({"op": "not", "arg": node} if neg else node)
    return {"tree": {"op": "and", "args": leaves}, "chips": chips, "rest": " ".join(rest), "notes": sorted(set(notes))}


def _q(v):
    return '"%s"' % v if re.search(r"\s", v) else v


def _iso(ts):
    return dt.datetime.fromtimestamp(ts).date().isoformat()


def _compact(n):
    for u, f in (("tb", 10**12), ("gb", 10**9), ("mb", 10**6), ("kb", 10**3)):
        if n % f == 0 and n >= f:
            return "%d%s" % (n // f, u)
    return "%db" % n


def compose(chips, rest, drop=None):
    """Query text from chips (minus the one with id `drop`) and the rest."""
    parts = [c["text"] for c in chips if c["id"] != drop]
    if rest:
        parts.append(rest)
    return " ".join(parts)


KIND_SQL = {"folder": "e.kind = 'dir'", "link": "e.kind = 'link'", "file": "e.kind = 'file'",
            "other": "e.kind = 'other'"}


def to_sql(node):
    if node.get("op") == "and":
        parts = [to_sql(a) for a in node["args"]]
        parts = [p for p in parts if p]
        return ("(" + " AND ".join(p[0] for p in parts) + ")", [x for p in parts for x in p[1]]) if parts else None
    if node.get("op") == "not":
        sub = to_sql(node["arg"])
        return ("NOT (" + sub[0] + ")", sub[1]) if sub else None
    f, c, v = node["field"], node["cmp"], node["value"]
    if f == "name":
        return "instr(e.lname, ?) > 0", [v.lower()]
    if f == "path":
        return "instr(lower(e.path), ?) > 0", [v.lower()]
    if f == "ext":
        return "e.ext = ?", [v]
    if f == "kind":
        if v in KIND_SQL:
            return "(" + KIND_SQL[v] + ")", []
        if v == "app":
            return "(e.kind = 'dir' AND e.ext = 'app')", []
        exts = KIND_EXTS[v]
        return "(e.kind = 'file' AND e.ext IN (%s))" % ",".join("?" * len(exts)), list(exts)
    if f == "root":
        p = v.rstrip("/")
        return "(e.path >= ? AND e.path < ?)", [p + "/", p + "0"]
    if f in ("size", "mtime", "btime", "atime"):
        col = {"size": "e.size"}.get(f, "e." + f)
        op = {"=": "=", ">": ">", "<": "<", ">=": ">=", "<=": "<="}[c]
        return "%s %s ?" % (col, op), [v]
    return None
