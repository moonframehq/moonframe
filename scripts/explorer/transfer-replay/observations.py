"""Reduce the two trusted synthetic renderer logs to geometry and opaque revisions."""

import json
import re
from pathlib import Path

WIDTHS = (260, 280, 320)
HOSTS = ("GPUI", "Rune")
UPDATE = "message delivered to update"
LOAD = "module reloaded"


def need(condition, reason):
    if not condition:
        raise ValueError(reason)


def revision(item, width, cause):
    need(item["width"] == width and item["cause"] == cause, "draw input or cause")
    need(re.fullmatch("[0-9a-f]{16}", item["revision"]), "revision")
    return item["revision"]


def geometry(line, prefix, stage):
    match = re.fullmatch(
        re.escape(prefix + stage) + r",draw=(\d+),name=(\[[0-9., ]+\]),time=(\[[0-9., ]+\])",
        line,
    )
    need(match, "missing " + stage + " geometry")
    name, time = map(json.loads, match.groups()[1:])
    # Compare relative placement because the passive input changes header height.
    x, y, w, h = name
    tx, ty, tw, th = time
    return {
        "draw": int(match[1]),
        "name": [x, w, h],
        "time": [tx, ty - y, tw, th],
    }


def extract(log: Path, host: str):
    text = log.read_text()
    need("test result: ok." in text, "incomplete host run")
    rows = {}
    for width in WIDTHS:
        for trace in ("false", "true"):
            start = f"visible_pick,width={width},trace={trace},undo=false,"
            need(text.count(start) == 1, "missing or ambiguous pick")
            block = text.split(start)[1].split("visible_pick,")[0]
            prefix = f"relay,{host},{width},{trace},"
            fields = [
                line for line in block.splitlines()
                if line.startswith(("replay_hit,", "visible_hit,", "replay_loaded,",
                                    prefix + "preview,", prefix + "apply,"))
            ]
            need(len(fields) == 5, "incomplete hit to reload sequence")
            hit, visible, preview, apply, loaded = fields
            if host == "GPUI":
                hit, visible = visible, hit
            need(hit.startswith("replay_hit,") and loaded.startswith("replay_loaded,"), "event order")
            pick = json.loads(hit.split(",", 1)[1])
            result = json.loads(loaded.split(",", 1)[1])
            base = revision(pick, width, UPDATE)
            need(result["cause"] in (LOAD, UPDATE), "loaded cause")
            end = revision(result, width, result["cause"])
            need(base != end, "stale host revision")
            need(pick["point"] == [70, 210], "pick point")
            path = pick["path"]
            need(0 < len(path) <= 12 and all(type(i) is int and 0 <= i < 64 for i in path), "path")
            draw = re.fullmatch(
                f"visible_hit,{host}," + r"draw=(\d+),point=\(70,210\),miss_rejected=true", visible
            )
            need(draw, "missing visible hit")
            before = geometry(preview, prefix, "preview")
            after = geometry(apply, prefix, "apply")
            need(before["name"] == after["name"] and before["time"] == after["time"], "geometry changed")
            rows[width, trace] = {
                "host": host,
                "inspection": trace == "true",
                "pick": {"revision": base, "draw": int(draw[1]), "cause": UPDATE,
                         "point": pick["point"], "path": path, "width": width},
                "preview": {"base": base, **before},
                "loaded": {"base": base, "revision": end, "cause": result["cause"], **after},
            }
    return rows
