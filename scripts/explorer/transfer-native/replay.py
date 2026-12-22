"""Check the archived observations, including known renderer differences."""
from pathlib import Path
import hashlib
import json

raw = Path(__file__).resolve().parent.parent / "raw/transfer-native"
original = "35ad18d6fe2fa2d9318a7fed815ada0a0cc0cbbefe123017262e8c807caa1679"
adaptive = "0e63d7c85ad4f39a62f8a6196cedf0aafed25d1d0d8986ce03353957d6412d33"


def pair(name):
    path = raw / f"{name}.jsonl"
    data = path.read_bytes()
    receipt = f"{hashlib.sha256(data).hexdigest()}  {path.name}"
    assert receipt in (raw / "restore.log").read_text().splitlines()
    items = [json.loads(s) for s in data.splitlines()]
    assert [item["engine"] for item in items] == ["gpui", "rune"]
    for item in items:
        assert item["alive"] and item["restored"]
        assert [e["status"] for e in item["events"] if e["step"] == "restore-pointer"] == [0]
    return items


def check(item):
    assert item["code"] == 0
    gpui = item["engine"] == "gpui"
    events = item["events"]
    assert all(a["us"] <= b["us"] for a, b in zip(events, events[1:]))
    states = {e["step"]: e for e in events if "fields" in e}
    steps = list(states)
    assert [e["name"] for e in events if e["step"] == "click"] == [
        "Inbox", "Map legend", "draft", "Inspect row", "Friday release",
        "Stack when narrow", "draft", "Reject", "draft", "Stack when narrow",
        "Approve change", "draft", "Review undo", "Approve undo", "draft",
    ]
    assert all(e["front"] and e["layout"] == "com.apple.keylayout.French"
               for e in events if "post" in e)
    changes = item["source"]
    assert [s["sha256"] for s in changes] == [original, adaptive, original]
    for name, change, result in zip(["Approve change", "Approve undo"], changes[1:], ["applied", "undone"]):
        click, = [e for e in events if e.get("name") == name]
        assert click["us"] < change["us"] < states[result]["us"]
    for i, event in enumerate(events):
        if "fields" not in event:
            continue
        focus = events[i + 1]
        assert focus["step"] == event["step"] + "-focus"
        assert focus["appStatus"] == focus["systemStatus"]
        assert focus.get("app") == focus.get("system")
        drafts = [field for field in event["fields"] if field["name"] == "draft"]
        if gpui:
            assert not drafts and focus["system"] == "AXWindow"
        elif drafts:
            draft, = drafts
            if draft["focused"]:
                assert focus["system"] == "AXTextArea"
            else:
                assert focus["systemStatus"] == -25212
            if "witness" in event:
                assert draft["value"] == event["witness"].split(":")[-1]
        if steps.index(event["step"]) >= steps.index("picked"):
            if "witness" in event:
                assert event["witness"].startswith("map:release:")
            if not gpui:
                assert {"Open Map legend", "Inspecting Friday release"} <= set(event["signs"])

    def value(step):
        state = states[step]
        if "witness" in state:
            return state["witness"].split(":")[-1]
        draft, = [f for f in state["fields"] if f["name"] == "draft"]
        return draft["value"]

    assert value("b") == value("picked") == value("preview") == "b"
    mode = item["mode"]
    if mode == "keys":
        assert not item["marks"]
        assert value("c") == value("rejected") == "bc"
    else:
        assert [int(s.split()[3]) for s in item["marks"]] == [1, 2, 0]
        assert value("mark") == value("replace") == "b"
        if mode == "mark":
            assert steps.index("replace") < steps.index("rejected") < steps.index("commit")
            assert value("rejected") == ("bかな" if gpui else "b")
            assert value("commit") == ("bかな仮名" if gpui else "b")
        else:
            assert steps.index("replace") < steps.index("commit") < steps.index("rejected")
            assert value("commit") == value("rejected") == "b仮名"
    base = value("commit" if mode == "mark" else "rejected")
    assert value("d") == value("resume") == base + ("d" if gpui else "")
    assert value("f") == value("fresh") == value("applied") == value("d") + "f"
    assert value("g") == value("resume-apply") == value("f") + ("g" if gpui else "")
    assert value("h") == value("inverse") == value("undone") == value("g") + "h"
    assert value("after-undo") == value("h") + ("b" if gpui else "")
    tail = value("after-undo")
    assert value("resume-undo") == value("left") == tail
    assert value("delete") == tail[:-2] + tail[-1]
    assert value("end") == tail[:-2] + "c" + tail[-1]
    if mode == "control":
        assert value("accent") == value("end")
        assert value("combined") == tail[:-2] + "cê" + tail[-1]
    if not gpui:
        for step in ("rejected", "d", "applied", "g", "undone", "after-undo", "left", "delete", "end"):
            field, = [f for f in states[step]["fields"] if f["name"] == "draft"]
            editing = step in ("left", "delete", "end")
            assert field["focused"] == editing
            assert field["range"] == [len(value(step)) - int(editing), 0]
    print(item["engine"], mode, "rejected", value("rejected"), "undone", value("undone"), "edited", value("end"))


if __name__ == "__main__":
    for name in ("pilot", "ready"):
        for item in pair(name):
            assert item["code"] == 3 and item["events"][-1]["reason"] == "missingButtons"
            assert not any(e["step"] == "click" for e in item["events"])
    gpui, rune = pair("bundle")
    assert gpui["code"] == 3 and gpui["events"][-1]["reason"] == "missingButtons"
    check(rune)
    for file, mode in (("keys", "keys"), ("marked", "mark"), ("control", "control")):
        for item in pair(file):
            assert item["mode"] == mode
            check(item)
