"""Drive a built engine against real video, subtitles and speakers (muted).

    uv run --no-project test_playback.py path/to/target/debug
"""

import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import time


def clip(directory):
    video = directory / "Film.mkv"
    metadata = directory / "chapters.txt"
    metadata.write_text(
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=4000\ntitle=Opening\n"
        "[CHAPTER]\nTIMEBASE=1/1000\nSTART=4000\nEND=12000\ntitle=Finale\n"
    )
    subprocess.run(
        [
            "ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "color=black:size=640x360:rate=24,drawbox=color=white:t=fill:enable=gte(t\\,8)",
            "-f", "lavfi", "-i", "sine=frequency=440", "-i", metadata, "-map_chapters", "2",
            "-t", "12", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", video,
        ],
        check=True,
    )
    return str(video)


def exercise(process, directory, binaries, video):
    messages = queue.Queue()

    def read():
        for line in process.stdout:
            messages.put(json.loads(line))

    threading.Thread(target=read, daemon=True).start()

    def send(command):
        print(json.dumps({"message": command}), file=process.stdin, flush=True)

    def until(ready, *, allow_error=False):
        deadline = time.monotonic() + 12
        state = None
        while time.monotonic() < deadline:
            try:
                state = messages.get(timeout=1)
            except queue.Empty:
                continue
            assert allow_error or not state.get("error"), state
            if ready(state):
                return state
        raise AssertionError(f"no matching state, last was {state}")

    def bright_pixels():
        image = directory / "frame.ppm"
        subprocess.run([binaries / "grab", image], check=True)
        return sum(x > 160 for x in image.read_bytes().split(b"\n", 3)[3])

    other = directory / "Next.mkv"
    os.link(video, other)
    paths = [video, str(other)]
    subs = Path(video).with_suffix(".srt")
    subs.write_text("1\n00:00:00,100 --> 00:00:10,500\nMatinee\n")
    send({"volume": 0})
    send({"open": video, "paths": paths})
    state = until(lambda s: s.get("state") == "playing" and s["position"] > 0.35)
    assert state["media"]["chosen"]["external"] == str(subs), state
    assert state["media"]["chapters"][1]["title"] == "Finale"
    assert state["next"] == other.name
    assert bright_pixels() > 50
    send("pause")
    paused = until(lambda s: s["state"] == "paused")
    abandoned = directory / "moonframe/images/matinee/abandoned"
    abandoned.mkdir(parents=True)
    (abandoned / ".lease").touch()
    for second in (9, 2, 9):
        send({"preview": second})
        state = until(lambda s: (s.get("preview") or {}).get("at") == second)
        assert state["state"] == "paused" and state["position"] == paused["position"]
        preview = Path(state["preview"]["path"])
        pixels = subprocess.check_output([
            "ffmpeg", "-loglevel", "error", "-i", preview, "-pix_fmt", "gray", "-f", "rawvideo", "-",
        ])
        assert len(pixels) == 192 * 108
        assert (min(pixels) > 220 if second >= 8 else max(pixels) < 20)
    assert not abandoned.exists()
    for second in range(11):
        send({"preview": second})
    until(lambda s: (s.get("preview") or {}).get("at") == 10)
    send({"preview": False})
    until(lambda s: s.get("preview") is None)
    send("next-chapter")
    until(lambda s: s["state"] == "paused" and 3.9 < s["position"] < 4.2)
    assert bright_pixels() > 50
    send({"subtitles": -1})
    until(lambda s: not s["media"]["chosen"].get("external") and s["written"] > 0)
    assert bright_pixels() == 0
    assert not preview.exists()
    send({"external": str(subs)})
    until(lambda s: s["media"]["chosen"].get("external") and s["written"] > 0)
    assert bright_pixels() > 50
    send("previous-chapter")
    until(lambda s: s["position"] < 0.2)
    send({"preferences": {"speed": 2, "scale": 1.2, "delay": 0.3, "audio_delay": 0.05}})
    until(lambda s: s["preferences"]["speed"] == 2 and s["written"] > 0)
    send("play")
    start = until(lambda s: s["state"] == "playing" and s["position"] > 0.3)
    now = time.monotonic()
    end = until(lambda s: s["position"] >= start["position"] + 2)
    speed = (end["position"] - start["position"]) / (time.monotonic() - now)
    assert 1.7 < speed < 2.3, speed
    assert end["media"]["chosen"]["external"] == str(subs)
    send({"seek": 11.4})
    until(lambda s: s.get("countdown") == 5)
    send("cancel-next")
    until(lambda s: s.get("countdown") is None and s["state"] == "ended")
    send("next")
    state = until(lambda s: s.get("file") == str(other) and s["state"] == "playing")
    assert state["preferences"]["speed"] == 2 and state["preferences"]["scale"] == 1.2
    assert state["preferences"]["delay"] == state["preferences"]["audio_delay"] == 0
    send({"open": video, "paths": paths, "start": 11.4})
    until(lambda s: s.get("countdown") == 5)
    until(lambda s: s.get("file") == str(other) and s["state"] == "playing")
    send("stop")
    until(lambda s: s["state"] == "idle")
    missing = str(directory / "Missing.mkv")
    send({"open": video, "paths": [video, missing, str(other)], "start": 0})
    until(lambda s: s["state"] == "playing" and s["next"] == "Missing.mkv")
    send("next")
    failed = until(lambda s: s["state"] == "error", allow_error=True)
    assert failed["next"] == other.name and "Missing.mkv" in failed["error"], failed
    send("next")
    recovered = until(lambda s: s["state"] == "playing" and s["file"] == str(other))
    assert recovered["next"] is None
    send({"open": missing, "paths": [missing, video]})
    failed = until(lambda s: s["state"] == "error", allow_error=True)
    assert failed["next"] == "Film.mkv"
    send("stop")
    assert until(lambda s: s["state"] == "idle")["next"] is None
    print(f"Playback passed, measured {speed:.2f}× at 2×")


if __name__ == "__main__":
    binaries = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        directory = Path(folder)
        movie = clip(directory)
        env = {k: v for k, v in os.environ.items() if not k.startswith("MATINEE_")}
        with subprocess.Popen(
            [binaries / "matinee-engine"], env=dict(env, XDG_STATE_HOME=folder, XDG_CACHE_HOME=folder),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        ) as player:
            try:
                exercise(player, directory, binaries, movie)
            finally:
                player.stdin.close()
                try:
                    player.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    player.kill()
            assert player.returncode == 0
