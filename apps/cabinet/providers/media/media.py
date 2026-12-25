#!/usr/bin/env python3
"""Cabinet's rich previews: the `media` provider.

Messages (JSON lines on stdin, `{"message": ...}`):
  {"open": "/abs/file"}              read what the file shows, nothing played
  {"scrub": {"path", "at"}}          `at` 0..1 of a video: one frame, newest wins
  "close"                            forget the file
Each reading is one JSON line holding the whole state (see `State.snapshot`).
Standard library only; slow work (ffmpeg, sips) runs on one worker thread
with the latest request winning; the main loop only parses lines.
"""

import json
import os
import queue
import stat
import sys
import threading

sys.dont_write_bytecode = True

import media_info as mi  # noqa: E402
import media_tools as tools  # noqa: E402

BUCKETS = 24  # distinct scrub frames across a movie


def valid_path(path):
    """The real path of a regular file named by an absolute path, or None."""
    if not isinstance(path, str) or not path.startswith("/") or "\0" in path or len(path) > 4096:
        return None
    try:
        real = os.path.realpath(path)
        return real if stat.S_ISREG(os.stat(real).st_mode) else None
    except OSError:
        return None


def bucket_time(at, duration):
    """The time of the scrub bucket `at` (0..1) falls in."""
    at = min(max(float(at), 0.0), 1.0)
    index = min(int(at * BUCKETS), BUCKETS - 1)
    return round(duration * (index + 0.5) / BUCKETS, 2), index


def describe(path):
    """Everything cheap to know about `path`: no outside program runs here."""
    st = os.stat(path)
    kind = mi.kind_of(path)
    out = {"path": path, "name": os.path.basename(path), "kind": kind, "state": "showing", "size": st.st_size,
           "rows": [["Size", mi.size_label(st.st_size)]]}
    rows = out["rows"]
    try:
        if kind == "image":
            dims = mi.image_size(path)
            if dims:
                out["dimensions"] = list(dims)
                rows.append(["Pixels", f"{dims[0]} × {dims[1]}"])
        elif kind == "pdf":
            pages = mi.pdf_pages(path)
            rows.append(["Pages", str(pages) if pages else "Unknown (compressed index)"])
            version = mi.pdf_version(path)
            if version:
                rows.append(["PDF version", version])
        elif kind == "archive":
            listed = mi.archive_entries(path)
            if listed is None:
                out["state"], out["error"] = "error", "Not a readable zip or tar archive"
            else:
                entries, total = listed
                out["entries"] = entries
                rows.append(["Entries", str(total) if total <= 100000 else "100000+"])
                if total > len(entries):
                    rows.append(["Listed", f"first {len(entries)}"])
        elif kind == "font":
            info = mi.font_info(path)
            if info is None:
                rows.append(["Font", "Format not read (WOFF and collections are not parsed)"])
            else:
                for label, key in (("Family", "family"), ("Style", "style"), ("Name", "full"), ("Format", "format"),
                                   ("Glyphs", "glyphs")):
                    if info.get(key) is not None:
                        rows.append([label, str(info[key])])
        elif kind in ("code", "markdown"):
            read = mi.read_text(path)
            if read is None:
                out["state"], out["error"] = "error", "Binary file"
            else:
                text, truncated, lines = read
                out.update(text=text, truncated=truncated, lang=mi.ext_of(path))
                rows.append(["Lines", f"{lines}+" if truncated else str(lines)])
    except Exception as err:  # a damaged file shows an error, not a crash
        out["state"], out["error"] = "error", f"Could not read: {type(err).__name__}"
    return out


def enrich(base):
    """The slower reading: outside programs, run on the worker thread."""
    path, kind, rows = base["path"], base["kind"], base["rows"]
    extra = {}
    if kind in ("video", "audio"):
        info = tools.probe(path)
        if not info:
            extra["note"] = "ffprobe is not installed, so duration and scrubbing are unavailable"
        if "duration" in info:
            extra["duration"] = info["duration"]
            rows.append(["Duration", mi.duration_label(info["duration"])])
        if info.get("video"):
            rows.append(["Video", f"{info['video']} {info.get('width')} × {info.get('height')}"])
        if info.get("audio"):
            rows.append(["Audio", f"{info['audio']} {info.get('rate') or ''} Hz".replace("  ", " ")])
        if kind == "audio":
            peaks = None
            if mi.ext_of(path) == "wav":
                try:
                    got = mi.wav_peaks(path)
                    peaks = got and got[0]
                except Exception:
                    peaks = None
            if peaks is None:
                pcm = tools.audio_pcm(path)
                peaks = mi.pcm_peaks(pcm) if pcm else None
            if peaks:
                extra["peaks"] = peaks
            elif "note" not in extra:
                extra["note"] = "Waveform needs ffmpeg for this format"
    elif kind == "pdf":
        image = tools.pdf_page_image(path)
        if image:
            extra["page_image"] = image
    elif kind == "image" and "dimensions" not in base:
        dims = tools.image_size(path)
        if dims:
            extra["dimensions"] = list(dims)
            rows.append(["Pixels", f"{dims[0]} × {dims[1]}"])
    extra["rows"] = rows
    return extra


class State:
    def __init__(self, emit):
        self.emit = emit
        self.lock = threading.Lock()
        self.wake = threading.Event()
        self.current = None  # the published reading
        self.generation = 0
        self.job = None  # ("open", gen, path) or ("scrub", gen, path, at)

    def push(self, reading):
        self.emit(dict(reading, generation=self.generation))

    def handle(self, message):
        if message == "close" or message == {"close": True}:
            with self.lock:
                self.generation += 1
                self.current, self.job = None, None
                self.push({"state": "idle"})
            return
        if not isinstance(message, dict):
            return
        if "open" in message:
            path = valid_path(message["open"])
            with self.lock:
                self.generation += 1
                if path is None:
                    self.current = {"state": "error", "error": "Not a regular file", "path": str(message["open"])[:4096]}
                    self.push(self.current)
                    return
                self.current = describe(path)
                self.current["requested_path"] = message["open"]
                self.current["slow"] = self.current["kind"] in ("video", "audio", "pdf") or (
                    self.current["kind"] == "image" and "dimensions" not in self.current)
                self.push(self.current)
                if self.current["slow"]:
                    self.job = ("open", self.generation, path)
                    self.wake.set()
        elif "scrub" in message and isinstance(message["scrub"], dict):
            req = message["scrub"]
            with self.lock:
                cur = self.current
                if not cur or cur.get("path") != valid_path(req.get("path")) or cur.get("kind") != "video":
                    return
                if not isinstance(req.get("at"), (int, float)) or not cur.get("duration"):
                    return
                self.job = ("scrub", self.generation, cur["path"], float(req["at"]))
                self.wake.set()

    def work(self):
        while True:
            self.wake.wait()
            with self.lock:
                job, self.job = self.job, None
                self.wake.clear()
            if job is None:
                continue
            kind, gen, path = job[0], job[1], job[2]
            if kind == "open":
                extra = enrich(self.current_copy(gen))
                with self.lock:
                    if gen != self.generation or not self.current:
                        continue
                    self.current.update(extra)
                    self.current["slow"] = False
                    self.push(self.current)
            else:
                with self.lock:
                    duration = (self.current or {}).get("duration") or 0
                seconds, index = bucket_time(job[3], duration)
                image = tools.frame(path, seconds)
                with self.lock:
                    if gen != self.generation or not self.current:
                        continue
                    if image:
                        self.current["frame"] = {"path": image, "at": seconds, "index": index}
                        self.current.pop("frame_error", None)
                    else:
                        self.current["frame_error"] = "ffmpeg is not available or could not decode this frame"
                    self.push(self.current)

    def current_copy(self, gen):
        with self.lock:
            return json.loads(json.dumps(self.current)) if gen == self.generation and self.current else {
                "path": "", "kind": "other", "rows": []}


def main():
    out_lock = threading.Lock()

    def emit(reading):
        with out_lock:
            print(json.dumps(reading, separators=(",", ":"), ensure_ascii=False), flush=True)

    state = State(emit)
    threading.Thread(target=state.work, daemon=True).start()
    emit({"state": "idle", "generation": 0})
    for line in sys.stdin:
        try:
            state.handle(json.loads(line)["message"])
        except (ValueError, KeyError, TypeError):
            print(f"not a message: {line[:200]!r}", file=sys.stderr, flush=True)


if __name__ == "__main__":
    main()
