"""Connect the public Relay offer to the specific pick and its pixel regression."""
import json
import unittest

from report import CASES, RAW
from test_visible import positions


def check(host, log):
    # The visible study already checks the renderer hit, preview, geometry,
    # before/after pixels, changed selection, idle behavior and blocked peer.
    lines = log.splitlines()
    visible = "\n".join(line for line in lines if not line.startswith(
        ("replay_hit,", "replay_loaded,", "transfer_")
    ))
    reference = (RAW / "visible-integrated" / f"{host}.log").read_text()
    if positions(host, visible) != positions(host, reference):
        raise ValueError("pick changed")

    events = iter(line for line in lines if line.startswith(("replay_", "transfer_")))

    def read(kind):
        event, _, data = next(events, "").partition(",")
        if event != kind:
            raise ValueError(f"expected {kind}, got {event}")
        return json.loads(data)

    def proposal(undo):
        reply = read("transfer_discovery")
        result = read("transfer_result")
        site = reply["offer"]
        layout = reply["layout"]
        if reply["permission"] != "none":
            raise ValueError("added permission")
        if (site["site"] != layout["feature"] or site["next"] != (0 if undo else 280)
                or layout["width"] != 260 or layout["input"] != "measured"
                or layout["minimum"] != (280 if undo else 0)
                or layout["comparison"] != ("<" if undo else ">=")):
            raise ValueError("wrong public width decision")
        expected = None if undo else {
            "site": site["site"], "change": "threshold", "intent": site["intents"]["threshold"]
        }
        if (result["revision"] != reply["revision"] or result["loaded"] == reply["revision"]
                or result["confirmation"] != expected):
            raise ValueError("result does not confirm the chosen offer")
        return result

    for width, _ in CASES:
        hit = read("replay_hit")
        edit = proposal(False) if width < 280 else None
        loaded = read("replay_loaded")
        if width != hit["width"] or width != loaded["width"] or hit["revision"] == loaded["revision"]:
            raise ValueError("wrong draw or stale load")
        if edit is not None:
            if edit["revision"] != hit["revision"] or edit["loaded"] != loaded["revision"]:
                raise ValueError("offer did not connect the picked and loaded revisions")
            if proposal(True)["revision"] in (hit["revision"], loaded["revision"]):
                raise ValueError("undo reused an old draw after search")
    if list(events):
        raise ValueError("extra event")


class TransferTests(unittest.TestCase):
    def test_same_draw_and_pixels(self):
        for host in ("GPUI", "Rune"):
            for suffix in ("", "-repeat"):
                check(host, (RAW / "transfer-integrated" / f"{host}{suffix}.log").read_text())

    def test_wrong_pick_or_permission(self):
        log = (RAW / "transfer-integrated/Rune.log").read_text()
        line = next(row for row in log.splitlines() if row.startswith("transfer_discovery,"))
        for field, value in (("revision", "another draw"), ("permission", "invoke")):
            offer = json.loads(line.split(",", 1)[1])
            offer[field] = value
            changed = log.replace(line, "transfer_discovery," + json.dumps(offer), 1)
            with self.assertRaises(ValueError):
                check("Rune", changed)


if __name__ == "__main__":
    unittest.main()
