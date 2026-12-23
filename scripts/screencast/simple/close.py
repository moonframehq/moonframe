#!/usr/bin/env python3
"""Ends the film on a closing screen, with a last sentence over it:

  close.py SKILL_DIR IN.mp4 OUT.mp4 ICON.png

The last picture blurs and dims. Windows from the film come up over it one
after the other, in a grid around the icon, the name and the address, while
features/closing.txt is spoken. Then everything fades to black.
The sentence is added to the subtitles beside IN, written beside OUT.
"""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

skill, film, out, icon = sys.argv[1:5]
sys.path.insert(0, skill + "/scripts")
import tts  # noqa: E402

VOICE = "elevenlabs:eric"
FONT = "/System/Library/Fonts/SFNS.ttf"
STARTS = 0.7  # the voice, after the film's last picture
RESTS = 1.6  # the screen, after the voice
FADES = 0.8

# Where the window is in the film's pixels, by its size: x, y, width, height.
WINDOW = (252, 66, 1416, 912)
SMALL = (552, 234, 816, 576)
# The grid, by rows: a scene of the film, as it looks when that scene ends.
GRID = [
    (4, SMALL), (6, WINDOW), (11, WINDOW),
    (17, WINDOW), None, (19, WINDOW),
    (15, WINDOW), (24, WINDOW), (7, WINDOW),
]
TILE = (466, 300)
GAP = 40
BEFORE = 2.4  # how long before the next sentence: its clicks come ahead of it
FIRST, NEXT = 0.6, 0.18  # when the first tile comes up, and each after it


def length(path):
    return float(subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(path)],
        check=True, capture_output=True, text=True).stdout)


def stamp(at):
    ms = round(at * 1000)
    return f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"


def magick(*args):
    subprocess.run(["magick", *map(str, args)], check=True)


def tile(film, at, window, cell, path):
    """The film's window at a time, small and with round corners, in its cell."""
    x, y, w, h = window
    shot = path.with_suffix(".shot.png")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", f"{at:.3f}", "-i", film, "-vf",
                    f"crop={w}:{h}:{x}:{y}", "-frames:v", "1", str(shot)], check=True)
    magick("-size", "1920x1080", "xc:none",
           "(", shot, "-alpha", "set",
           "(", "-size", f"{w}x{h}", "xc:none", "-fill", "white",
           "-draw", f"roundrectangle 1,1 {w - 2},{h - 2} 24,24", ")",
           "-compose", "DstIn", "-composite", "-compose", "Over",
           "-fill", "none", "-stroke", "#ffffff40", "-strokewidth", "4",
           "-draw", f"roundrectangle 2,2 {w - 3},{h - 3} 24,24", "-stroke", "none",
           "-filter", "Lanczos", "-resize", f"{TILE[0]}x{TILE[1]}",
           "(", "+clone", "-background", "black", "-shadow", "70x14+0+8", ")",
           "+swap", "-background", "none", "-layers", "merge", "+repage", ")",
           "-gravity", "center", "-geometry",
           f"{(cell % 3 - 1) * (TILE[0] + GAP):+}{(cell // 3 - 1) * (TILE[1] + GAP):+}",
           "-composite", f"PNG32:{path}")


text = (Path(__file__).parent / "features/closing.txt").read_text().strip()
lines = Path(film).with_suffix(".srt").read_text().strip()
starts = [int(h) * 3600 + int(m) * 60 + int(s) + int(ms) / 1000 for h, m, s, ms in
          re.findall(r"^(\d+):(\d+):(\d+),(\d+) -->", lines, re.M)]
work = Path(tempfile.mkdtemp())
voice, card = work / "closing.mp3", work / "card.png"
tts.synthesize(VOICE, text, "en", voice, Path("target/screencasts/tts-cache"))
magick("-size", "1920x1080", "xc:none", "(", icon, "-resize", "150x150", ")",
       "-gravity", "center", "-geometry", "+0-76", "-composite",
       "-font", FONT, "-fill", "white", "-pointsize", "64", "-annotate", "+0+48", "Simple",
       "-fill", "#ffffffc8", "-pointsize", "30", "-annotate", "+0+108", "moonframe.dev/simple",
       f"PNG32:{card}")
layers = [card]
for cell, item in enumerate(GRID):
    if item:
        scene, window = item
        layers.append(work / f"{cell}.png")
        tile(film, starts[scene] - BEFORE, window, cell, layers[-1])

end = length(film)
extra = STARTS + length(voice) + RESTS + FADES
same = "fps=60,format=yuv420p,setsar=1,settb=1/60"
delay = round((end + STARTS) * 1000)
still = ["-loop", "1", "-framerate", "60", "-t", f"{extra + 0.9:.3f}", "-i"]
fades, below = [], "back"
for i in range(len(layers)):
    # The card first, then a tile at a time.
    at = FIRST + i * NEXT
    fades.append(f"[{i + 1}:v]format=rgba,fade=in:st={at:.2f}:d=0.5:alpha=1[l{i}];"
                 f"[{below}][l{i}]overlay=shortest=1[o{i}];")
    below = f"o{i}"
said = len(layers) + 1
subprocess.run([
    "ffmpeg", "-v", "error", "-y", "-i", film,
    *[part for layer in layers for part in (*still, str(layer))], "-i", str(voice),
    "-filter_complex", f"""
    [0:v]split[film][tail];
    [tail]trim=start={end - 0.1:.3f},select='eq(n,0)',setpts=PTS-STARTPTS,
        format=gbrp,gblur=sigma=130:steps=3,
        colorlevels=romax=0.7:gomax=0.7:bomax=0.7,format=yuv420p,
        loop=loop=-1:size=1,setpts=N/60/TB,fps=60,trim=duration={extra + 0.9:.3f},
        noise=alls=3,{same}[back];
    {"".join(fades)}
    [{below}]{same}[closing];
    [film]{same}[whole];
    [whole][closing]xfade=transition=fade:duration=0.9:offset={end - 0.9:.3f},
        fade=out:st={end + extra - FADES - 0.05:.3f}:d={FADES}[v];
    [{said}:a]loudnorm=I=-16:TP=-1.5,aresample=48000,adelay={delay}|{delay}[last];
    [0:a]aresample=48000,apad=pad_dur={extra:.3f}[talk];
    [talk][last]amix=inputs=2:normalize=0:duration=first[a]""",
    "-map", "[v]", "-map", "[a]", "-t", f"{end + extra:.3f}",
    "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
    "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", out], check=True)

number = int(lines.split("\n\n")[-1].split("\n")[0]) + 1
when = f"{stamp(end + STARTS)} --> {stamp(end + STARTS + length(voice))}"
Path(out).with_suffix(".srt").write_text(f"{lines}\n\n{number}\n{when}\n{text}\n")
