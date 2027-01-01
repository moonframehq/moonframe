"""First visible provider text through real GUI chat, tested only on isolated Xvfb."""
import argparse
import json
import os
from pathlib import Path
import secrets
import signal
import statistics
import struct
import time
from PIL import ImageChops
from frames import HERE, now
from session import Session

PAIRS = [("Sunrise", "Mountain"), ("Harvest", "Fountain"), ("Sunset", "Orchard"),
       ("Meadow", "Garden"), ("River", "Jasmine")]


class Bench:
    def __init__(self, app):
        self.s = app
        self.metrics = []
        self.samples = []
        self.window = app.window
        self.turn = None
        self.complete = False

    def snap(self, name="screen", delay=.3):
        time.sleep(delay)
        self.s.save(name)
        print("capture", name, self.s.out, flush=True)

    def x(self, *args):
        result = self.s.x(*args)
        if result: print(result, flush=True)

    def cli(self, *args):
        if self.s.app != "sheprd": raise RuntimeError("Sheprd control is for its private window only")
        if not any(path.is_socket() for path in (self.s.home / "s").rglob("control.sock")):
            raise RuntimeError("Private control endpoint missing")
        result = self.s.command([self.s.bin / "sheprd", *args, "--json"])
        return json.loads(result)

    def click(self, x, y):
        self.x("mousemove", x, y, "click", 1, "mousemove", 5, 5)

    def key(self, key):
        self.x("key", "--clearmodifiers", key)

    def submit(self, text="Read fixture.txt"):
        self.prompt_id = "trial" + secrets.token_hex(6)
        self.x("type", "--delay", 28, f"{text} {self.prompt_id}")
        time.sleep(.2)
        self.key("Return")

    def take(self, callid=None, timeout=15):
        self.turn = self.s.server.take(self.prompt_id, callid, timeout)
        self.callid = callid
        for directory in self.s.home.rglob("window-*"):
            if directory.is_dir() and directory.parent.name == "mods" and directory.resolve().is_relative_to(self.s.home):
                (directory / "fixture.txt").write_text("synthetic read result\n")
        print("received streamed request", flush=True)

    def gate(self, marker, phase, delay_ms=0):
        # No other code can emit the next event. The server holds the socket
        # while the display observer and OCR run independently.
        time.sleep(delay_ms / 1000)
        before = self.s.frames.grab()[2]
        sent = self.turn.text(marker)
        proof = self.s.frames.confirm(marker, sent, before, self.s.out / f"{marker}.png")
        if not self.turn.still_open():
            raise RuntimeError("stream released early")
        proof["phase"] = phase
        if self.callid:
            proof["verified_tool_call"] = self.callid
        proof["provider_wait_ms"] = delay_ms
        proof["present_attempts"] = sum(sent <= e <= proof["captured_ns"] for e in self.presents())
        proof["gate_open_ns"] = now()
        print(json.dumps(proof), flush=True)
        self.samples.append(proof)
        self.flush()

    def finish(self):
        self.turn.text(" complete.")
        self.turn.finish()
        self.turn = None
        time.sleep(.9)

    def stop(self):
        started = now()
        self.key("Escape")
        if not self.turn.cancelled():
            raise RuntimeError("stream connection stayed open")
        self.metrics.append(dict(phase="cancel", close_ms=(now() - started) / 1e6))
        self.turn = None
        self.snap("cancelled", .9)
        self.flush()

    def drawn(self):
        path = self.s.home / "frames.jsonl"
        if not path.exists(): return None
        # The profiler can be partway through appending a JSON record.
        complete, _, _ = path.read_bytes().rpartition(b"\n")
        if not complete: return None
        sample = json.loads(complete.rsplit(b"\n", 1)[-1])
        return (sample["unix_ms"], sum(b["drawn"] for b in sample["by_refresh"]))

    def presents(self):
        log = self.s.home / "presents"
        if not log.exists(): return []
        return [stamp for stamp, in struct.iter_unpack("=Q", log.read_bytes())]

    def watch(self, phase, seconds=3, marker=None):
        time.sleep(1)
        baseline = self.s.frames.grab()[2]
        initial = self.drawn()
        # Capture the baseline *before* the first hidden delta. The provider
        # timestamps it immediately before writing to the socket.
        start = self.turn.text(marker) if marker else now()
        if marker:
            for n in range(12):
                self.turn.text(" word")
                time.sleep(seconds / 12)
        else:
            time.sleep(seconds)
        end = now()
        last = self.drawn()
        metric = dict(phase=phase, ms=(end - start) / 1e6, damage_captures=self.s.frames.count(start, end))
        pictures = [i for _, stamp, i in self.s.frames.ring.copy() if start <= stamp < end]
        if len(pictures) == metric["damage_captures"]:
            # The union of changed pixel bounds distinguishes a small
            # blinking caret from changes to the whole transcript.
            boxes = []
            for picture in pictures:
                changed = ImageChops.difference(picture, baseline).getbbox()
                if changed: boxes.append(changed)
            metric["changed_frames"] = len(boxes)
            if boxes:
                metric["changed_bbox"] = [min(b[0] for b in boxes), min(b[1] for b in boxes),
                                       max(b[2] for b in boxes), max(b[3] for b in boxes)]
        events = self.presents()
        if events: metric.update(present_attempts=sum(start <= e < end for e in events))
        if initial and last:
            metric.update(profiled_ms=last[0] - initial[0], drawn=last[1] - initial[1])
        self.metrics.append(metric)
        self.flush()
        print(metric, flush=True)
        return start, baseline

    def hidden(self):
        self.submit("Wait for the next message")
        self.take()
        self.gate("Clover", "visible_control")
        self.x("windowunmap", self.window)
        time.sleep(.4)
        self.snap("hidden")
        sent, before = self.watch("unmapped_stream", 2, marker=" Blueberry")
        self.x("windowmap", self.window)
        self.x("windowfocus", self.window)
        self.s.frames.confirm("Blueberry", sent, before, self.s.out / "remapped.png")
        self.finish()

    def flush(self):
        report = dict(app=self.s.app, transport=self.s.server.transport,
                      samples=self.samples, checks=self.metrics, complete=self.complete)
        if self.s.bundle:
            report["launch"] = "bundle"
        for phase in ["before_tool", "after_tool"]:
            data = [s["first_ms"] for s in self.samples if s["phase"] == phase]
            if data: report[phase] = dict(n=len(data), median=statistics.median(data), samples=data)
        (self.s.out / "timings.json").write_text(json.dumps(report, indent=2) + "\n")

    def approve(self, number):
        deadline = time.monotonic() + 35
        while time.monotonic() < deadline:
            words = self.s.frames.words()
            tokens = [word.lower().strip("[]()|{}") for word, _ in words]
            for i, (word, box) in enumerate(words):
                if tokens[i:i + 2] == ["allow", "once"] and any("fixture.txt" in w for w in tokens):
                    self.s.save(f"permission-{number}")
                    self.click((box[0] + box[2]) // 2, (box[1] + box[3]) // 2)
                    return
            time.sleep(.1)
        raise RuntimeError("file permission missing")

    def run(self, count):
        if self.s.app == "sheprd":
            self.cli("chat", "new", "moltis")
            until = time.monotonic() + 15
            while time.monotonic() < until:
                time.sleep(.2)
                matches = [tab for tab in self.cli("tab", "list") if tab.get("title") in ("Lumen", "Moltis")]
                if len(matches) == 1: break
            else:
                raise RuntimeError("private Lumen tab missing")
            self.cli("tab", "focus", str(matches[0]["id"]))
            time.sleep(1)
        self.snap("ready")
        for number, (pre, post) in enumerate(PAIRS[:count], 1):
            self.submit(f"Read fixture.txt for sample {number}")
            self.take()
            if self.s.bundle and number == 1:
                self.s.verify_bundle_worker()
            self.gate(pre, "before_tool", 50*(number - 1))
            self.turn.tool(f"paint-{number}")
            self.approve(number)
            self.take(callid=f"paint-{number}")
            self.gate(post, "after_tool", 50*(number - 1))
            self.finish()
            self.snap(f"finished-{number}")
        self.watch("idle")
        # PointerRoot with the pointer outside the app removes the focus
        # and any blinking caret without showing a second application.
        self.x("mousemove", 1, 1, "windowfocus", 1)
        self.watch("unfocused_idle")
        self.snap("unfocused")
        self.x("windowfocus", self.window)
        time.sleep(.25)
        self.submit("Please stop after a moment")
        self.take()
        self.gate("Lantern", "cancel")
        self.stop()
        self.watch("cancelled_idle")
        self.hidden()
        if not self.presents():
            raise RuntimeError("Vulkan present observer saw no activity")
        self.complete = True
        self.flush()


def interrupted(signum, _frame):
    # A terminated driver must still tear down private sessions and Xvfb.
    raise SystemExit(128 + signum)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("app", choices=["simple", "sheprd"])
    p.add_argument("--bundle", action="store_true", help="launch a packaged Simple directly")
    p.add_argument("--mf", type=Path, default=Path(os.environ.get("MF", ".")))
    p.add_argument("--helper", type=Path, default=HERE / "build/debug/sheprd-acp")
    p.add_argument("--bin", type=Path, default=HERE / "build/debug")
    p.add_argument("--out", type=Path)
    p.add_argument("--transport", choices=["sse", "websocket"], default="sse")
    p.add_argument("--pairs", type=int, choices=range(1, len(PAIRS) + 1), default=5)
    args = p.parse_args()
    path = args.out or HERE / f"{args.app}-{os.getpid()}"
    session = Session(args.app, path, args.mf, args.helper, args.bin, args.transport, bundle=args.bundle)
    print(path, flush=True)
    try:
        signal.signal(signal.SIGTERM, interrupted)
        session.start()
        b = Bench(session)
        b.run(args.pairs)
    finally:
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        session.close()


if __name__ == "__main__": main()
