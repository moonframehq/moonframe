#!/usr/bin/env python3
"""Puts the cold open before the film:

  cold.py SKILL_DIR IN.mp4 OUT.mp4

A few seconds of the agents that work in one window (the scene SCENE), closer
than the film shows it later, with features/cold.txt said over them. The
subtitles and the chapters of IN are moved along, and written with OUT.
"""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import look

VOICE = "elevenlabs:eric"
SCENE = "pointers"
LATER = 0.2  # after the scene's first word, just before the agents begin
STARTS = 0.6  # the voice
RESTS = 0.9  # after it
CROSS = 0.6  # into the opening
CLOSER = 1.3  # how much larger it begins
SAME = "fps=60,format=yuv420p,setsar=1,settb=1/60"


def seconds(stamp):
    h, m, s, ms = map(int, re.split("[:,]", stamp))
    return h * 3600 + m * 60 + s + ms / 1000


def stamp(at):
    ms = round(at * 1000)
    return f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"


def told(*args):
    return subprocess.run(["ffprobe", "-v", "error", *map(str, args)], check=True, capture_output=True, text=True).stdout


def length(path):
    return float(told("-show_entries", "format=duration", "-of", "csv=p=0", path))


skill, film, out = sys.argv[1:4]
sys.path.insert(0, skill + "/scripts")
import tts  # noqa: E402

says = dict(re.findall(r"^## (\S+)\nen: (.+)$", (look.HERE / "features/simple-tour.md").read_text(), re.M))
entries = [entry.split("\n", 2) for entry in Path(film).with_suffix(".srt").read_text().strip().split("\n\n")]
lines = [(*map(seconds, entry[1].split(" --> ")), entry[2]) for entry in entries]
begins = next(start for start, _, words in lines if words == says[SCENE]) + LATER

with tempfile.TemporaryDirectory() as folder:
    voice = Path(folder) / "voice.mp3"
    text = (look.HERE / "features/cold.txt").read_text().strip()
    tts.synthesize(VOICE, text, "en", voice, Path("target/screencasts/tts-cache"))
    lasts = STARTS + length(voice) + RESTS + CROSS
    later = lasts - CROSS  # how much later the film is
    # The chapters start again with the film, whose first one is the opening's.
    marks = [("Agents at work", 0.0, later)] + [
        (title, float(start) + later, float(end) + later) for start, end, title in
        (line.split("|", 2) for line in told("-show_entries", "chapter=start_time,end_time:chapter_tags=title",
                                             "-of", "compact=p=0:nk=1", film).split("\n") if line)]
    listed = Path(folder) / "chapters.txt"
    listed.write_text(";FFMETADATA1\n" + "".join(
        f"[CHAPTER]\nTIMEBASE=1/1000\nSTART={round(at * 1000)}\nEND={round(until * 1000)}\ntitle={name}\n"
        for name, at, until in marks))
    zoom = f"(1+{CLOSER - 1}*pow(1-min(1,t/{lasts:.3f}),2))"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", f"{begins:.3f}", "-t", f"{lasts:.3f}", "-i", film,
                    "-i", film, "-i", voice, "-f", "ffmetadata", "-i", listed, "-filter_complex", f"""
        [0:v]fps=60,setpts=PTS-STARTPTS,scale=w='2*trunc(960*{zoom})':h='2*trunc(540*{zoom})':eval=frame:flags=bicubic,
            crop=1920:1080:(iw-1920)/2:(ih-1080)/2,{SAME},fade=in:d=0.3[cold];
        [1:v]{SAME}[film];
        [cold][film]xfade=transition=fade:duration={CROSS}:offset={later:.3f},{SAME}[v];
        [2:a]loudnorm=I=-16:TP=-1.5,aresample=48000,aformat=channel_layouts=stereo,adelay={round(STARTS * 1000)}:all=1[said];
        [1:a]aresample=48000,aformat=channel_layouts=stereo,adelay={round(later * 1000)}:all=1[talk];
        [talk][said]amix=inputs=2:normalize=0:duration=first[a]""",
                    "-map", "[v]", "-map", "[a]", "-map_chapters", "3",
                    "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", out], check=True)
    lines = [(STARTS, STARTS + length(voice), text), *((start + later, end + later, words) for start, end, words in lines)]
    Path(out).with_suffix(".srt").write_text("\n\n".join(
        f"{number}\n{stamp(start)} --> {stamp(end)}\n{words}" for number, (start, end, words) in enumerate(lines, 1)) + "\n")
