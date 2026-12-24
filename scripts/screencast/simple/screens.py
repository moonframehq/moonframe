#!/usr/bin/env python3
"""Puts the opening and the closing screen on the film:

  screens.py SKILL_DIR IN.mp4 OUT.mp4 ICON.png

Both are a grid of windows from the film around Simple's icon, over a blurred
picture of the desktop. The opening covers the first two sentences: the
windows come up one after the other, then each turns into another. The closing
follows the last scene, with features/closing.txt spoken over it, which is
added to the subtitles beside IN, written beside OUT.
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

# Where the window is in the film's pixels, by its size: x, y, width, height.
WINDOW = (252, 66, 1416, 912)
SMALL = (552, 234, 816, 576)
# The grid, by rows: a scene of the film, as it looks when that scene ends.
GRID = [4, 6, 11, 17, None, 19, 15, 24, 7]
# What each turns into in the opening.
THEN = [9, 19, 13, 15, None, 24, 11, 6, 17]
SMALL_SCENES = {4}  # before the window grew
TILE = (466, 300)
GAP = 40
BEFORE = 2.4  # how long before the next sentence: its clicks come ahead of it

DEMO = 3  # the sentence the demo starts with, after the opening
CROSS = 0.8  # from the opening to the film, and from the film to the closing
STARTS = 0.7  # the closing's voice, after the film's last picture
RESTS = 1.6  # the closing screen, after its voice
FADES = 0.8  # to black
SAME = "fps=60,format=yuv420p,setsar=1,settb=1/60"

folder = tempfile.TemporaryDirectory()  # removed as this ends, or fails
work = Path(folder.name)


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, args)], check=True)


def magick(*args):
    subprocess.run(["magick", *map(str, args)], check=True)


def length(path):
    return float(subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(path)],
        check=True, capture_output=True, text=True).stdout)


def stamp(at):
    ms = round(at * 1000)
    return f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"


def tile(scene, cell):
    """A scene's window, small and with round corners, in its cell of the grid."""
    path, shot = work / f"{scene}-{cell}.png", work / f"{scene}.png"
    x, y, w, h = SMALL if scene in SMALL_SCENES else WINDOW
    if not shot.exists():
        ffmpeg("-ss", f"{starts[scene] - BEFORE:.3f}", "-i", film,
               "-vf", f"crop={w}:{h}:{x}:{y}", "-frames:v", "1", shot)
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
    return path


def card(name, address):
    """The middle of the grid: the icon, the name and maybe the address."""
    path = work / f"{name}-card.png"
    down = 0 if address else 24
    words = ["-fill", "#ffffffc8", "-pointsize", "30", "-annotate", "+0+108", address]
    magick("-size", "1920x1080", "xc:none", "(", icon, "-resize", "150x150", ")",
           "-gravity", "center", "-geometry", f"+0{down - 76:+}", "-composite",
           "-font", FONT, "-fill", "white", "-pointsize", "64",
           "-annotate", f"+0+{48 + down}", "Simple", *(words if address else []), f"PNG32:{path}")
    return path


def screen(name, behind, seconds, layers):
    """A clip of `layers`, (picture, when it fades in), over a blurred moment of the film."""
    path = work / f"{name}.mp4"
    inputs, steps, below = [], [], "back"
    for i, (picture, at) in enumerate(layers):
        inputs += ["-loop", "1", "-framerate", "60", "-t", f"{seconds:.3f}", "-i", picture]
        steps.append(f"[{i + 1}:v]format=rgba,fade=in:st={at:.2f}:d=0.5:alpha=1[l{i}];"
                     f"[{below}][l{i}]overlay=shortest=1[o{i}];")
        below = f"o{i}"
    ffmpeg("-ss", f"{behind:.3f}", "-i", film, *inputs, "-filter_complex", f"""
        [0:v]select='eq(n,0)',setpts=PTS-STARTPTS,format=gbrp,gblur=sigma=130:steps=3,
            colorlevels=romax=0.7:gomax=0.7:bomax=0.7,format=yuv420p,
            loop=loop=-1:size=1,setpts=N/60/TB,fps=60,trim=duration={seconds:.3f},
            noise=alls=3,{SAME}[back];
        {"".join(steps)}[{below}]{SAME}[v]""",
           "-map", "[v]", "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", path)
    return path


lines = Path(film).with_suffix(".srt").read_text().strip()
starts = [int(h) * 3600 + int(m) * 60 + int(s) + int(ms) / 1000 for h, m, s, ms in
          re.findall(r"^(\d+):(\d+):(\d+),(\d+) -->", lines, re.M)]
end = length(film)
cells = [cell for cell, scene in enumerate(GRID) if scene]

# The first windows come up during the first sentence, and turn into others
# during the second. The film is back before the demo's first key.
demo = starts[DEMO - 1] - 1.7
first, second = starts[0] + 0.8, starts[1] + 0.4
up = (starts[1] - 1.2 - first) / len(cells)
turn = (demo - CROSS - 0.9 - second) / len(cells)
opening = screen("opening", demo, demo, [
    (card("opening", ""), 0.1),
    *((tile(GRID[cell], cell), first + i * up) for i, cell in enumerate(cells)),
    *((tile(THEN[cell], cell), second + i * turn) for i, cell in enumerate(cells))])

text = (Path(__file__).parent / "features/closing.txt").read_text().strip()
voice = work / "closing.mp3"
tts.synthesize(VOICE, text, "en", voice, Path("target/screencasts/tts-cache"))
extra = STARTS + length(voice) + RESTS + FADES
closing = screen("closing", end - 0.1, extra + CROSS, [
    (card("closing", "moonframe.dev/simple"), 0.6),
    *((tile(GRID[cell], cell), 0.78 + i * 0.18) for i, cell in enumerate(cells))])

delay = round((end + STARTS) * 1000)
ffmpeg("-i", film, "-i", opening, "-i", closing, "-i", voice, "-filter_complex", f"""
    [0:v]trim=start={demo - CROSS:.3f},setpts=PTS-STARTPTS,{SAME}[film];
    [1:v]fade=in:d=0.4,{SAME}[opening];
    [2:v]{SAME}[closing];
    [opening][film]xfade=transition=fade:duration={CROSS}:offset={demo - CROSS:.3f},{SAME}[begun];
    [begun][closing]xfade=transition=fade:duration={CROSS}:offset={end - CROSS:.3f},
        fade=out:st={end + extra - FADES - 0.05:.3f}:d={FADES}[v];
    [3:a]loudnorm=I=-16:TP=-1.5,aresample=48000,adelay={delay}|{delay}[last];
    [0:a]aresample=48000,apad=pad_dur={extra:.3f}[talk];
    [talk][last]amix=inputs=2:normalize=0:duration=first[a]""",
       "-map", "[v]", "-map", "[a]", "-t", f"{end + extra:.3f}",
       "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
       "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", out)

when = f"{stamp(end + STARTS)} --> {stamp(end + STARTS + length(voice))}"
Path(out).with_suffix(".srt").write_text(f"{lines}\n\n{len(starts) + 1}\n{when}\n{text}\n")
