"""Lay the tour's speech and subtitles over the recorded scene times.

The first line can wait for the UI. Additional lines have their own times
so that a request and its result don't need to be spoken in one breath.
"""
import re
import subprocess
import sys
from pathlib import Path

import look


def seconds(stamp):
    h, m, s, ms = map(int, re.split("[:,]", stamp))
    return h * 3600 + m * 60 + s + ms / 1000


def stamp(at):
    ms = round(at * 1000)
    return f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"


def duration(path):
    return float(subprocess.check_output(["ffprobe", "-v", "error", "-show_entries",
                                          "format=duration", "-of", "csv=p=0", path]))


def narrate(skill, take, out):
    sys.path.insert(0, str(skill / "scripts"))
    import tts

    starts = [seconds(t) for t in re.findall(r"^(\d+:\d+:\d+,\d+) -->", take.with_suffix(".srt").read_text(), re.M)]
    folder = Path("target/film/readings")
    folder.mkdir(parents=True, exist_ok=True)
    inputs, filters, cues = [], [], []
    end = 0
    for name, start in zip(look.SCENES, starts, strict=True):
        for i, (delay, words) in enumerate(look.LINES[name]):
            at = start + delay
            if at < end + 0.25:
                raise ValueError(f"{name}: leave a pause after the previous line ({end:.2f}s to {at:.2f}s)")
            voice = folder / f"{name}-{i}.mp3"
            tts.synthesize("elevenlabs:eric", words, "en", voice, Path("target/screencasts/tts-cache"))
            end = at + duration(voice)
            cues.append((at, end, words))
            number = len(cues)
            inputs.extend(["-i", voice])
            filters.append(f"[{number}:a]aresample=48000,adelay={round(at * 1000)}:all=1[a{number}]")
    length = duration(take)
    if end > length:
        raise ValueError("the last line runs past the recording")
    mix = "".join(f"[a{i}]" for i in range(1, len(cues) + 1))
    filters.append(f"{mix}amix=inputs={len(cues)}:normalize=0,loudnorm=I=-16:TP=-1.5,aresample=48000,apad[voice]")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", take, *inputs, "-filter_complex", ";".join(filters),
                    "-map", "0:v", "-map", "[voice]", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k",
                    "-ac", "2", "-t", f"{length:.3f}", out], check=True)
    subs = []
    for i, (at, stop, words) in enumerate(cues, 1):
        until = min(stop + 1, cues[i][0] if i < len(cues) else length)
        subs.append(f"{i}\n{stamp(at)} --> {stamp(until)}\n{words}")
    out.with_suffix(".srt").write_text("\n\n".join(subs) + "\n")


if __name__ == "__main__":
    narrate(*map(Path, sys.argv[1:]))
