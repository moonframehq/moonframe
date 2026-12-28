#!/usr/bin/env python3
"""Puts the opening and the closing screen on the film:

  screens.py SKILL_DIR IN.mp4 OUT.mp4 ICON.png

Both start around Simple's icon, over a blurred picture of the desktop. The
opening is a grid of Simple's windows, all different, and covers the first two
sentences: they come up one after the other, then each turns into another, and
what Simple is made with shows under its name as it is said. The closing
follows the last scene: a wall of components (wall.py) that fills as
features/closing.txt is spoken, what else the app has (pills.py), then that
Simple is open source and where to get it (ending.py). What is said is added to
the subtitles beside IN, written beside OUT.
"""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

skill, film, out, icon = sys.argv[1:5]
sys.path.insert(0, skill + "/scripts")
import ending  # noqa: E402
import look  # noqa: E402
import pills  # noqa: E402
import tts  # noqa: E402
import wall  # noqa: E402

VOICE = "elevenlabs:eric"
FONT = "/System/Library/Fonts/SFNS.ttf"

# Where the window is in the film's pixels, by its size: x, y, width, height.
WINDOW = (252, 66, 1416, 912)
SMALL = (552, 234, 816, 576)
# The grid, by rows: a scene of the film by its name, as it looks when that scene ends, or
# a window photographed for it (windows.py). None is there twice, or is another
# version of one that is.
GRID = ["sky", "trip", "rent", "order-text", None, "recipe", "run", "keep", "toast"]
# What each turns into.
THEN = ["drums", "colors", "move", "invoice", None, "news", "page", "offers", "mission"]
WINDOWS = Path("target/film/windows")
SMALL_SCENES = {"sky"}  # before the window grew
# What Simple is made with, as the second sentence names it.
MADE_WITH = {
    "Rust": "logos/rust.png",
    "Moonframe": "../../../assets/icon.png",
    "GPUI": "logos/gpui.png",
    "Luau": "logos/luau.png",
}
TILE = (466, 300)
GAP = 40
BEFORE = 2.4  # how long before the next sentence: its clicks come ahead of it

DEMO = 3  # the sentence the demo starts with, after the opening
CROSS = 0.8  # from the opening to the film, and from the film to the closing
STARTS = 0.7  # the closing's voice, after the film's last picture
RESTS = 3.4  # the closing screen, after its voice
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


def over(scene):
    """When a scene is about to end."""
    # These windows finish loading just before the next line.
    before = 0.35 if scene in {"rent", "page", "news"} else BEFORE
    if scene == "keep":
        return starts[look.number(scene) - 1] + 1.7
    return starts[look.number(scene) - 1 + len(look.LINES[scene])] - before


def tile(scene, cell):
    """A scene's window, small and with round corners, in its cell of the grid."""
    path, shot = work / f"{scene}-{cell}.png", work / f"{scene}.png"
    x, y, w, h = SMALL if scene in SMALL_SCENES else WINDOW
    if scene not in look.SCENES:
        magick(WINDOWS / f"{scene}.png", "-filter", "Lanczos", "-resize", "1920x1080!",
               "-crop", f"{w}x{h}+{x}+{y}", "+repage", shot)
    elif not shot.exists():
        ffmpeg("-ss", f"{over(scene):.3f}", "-i", film,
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


def card():
    """The middle of the opening's grid: the icon and the name, over the logos."""
    path = work / "card.png"
    magick("-size", "1920x1080", "xc:none", "(", icon, "-resize", "132x132", ")",
           "-gravity", "center", "-geometry", "+0-87", "-composite",
           look.text("Simple", 68, work / "name.png"), "-geometry", "+0+30", "-composite", f"PNG32:{path}")
    return path


def logo(name, place):
    """A logo with its name, in its place of the row under the film's name."""
    path = work / f"{name}-logo.png"
    x = (place - (len(MADE_WITH) - 1) / 2) * 112
    magick("-size", "1920x1080", "xc:none",
           "(", Path(__file__).parent / MADE_WITH[name], "-trim", "-resize", "54x54", ")",
           "-gravity", "center", "-geometry", f"{x:+.0f}+110", "-composite",
           "-font", FONT, "-fill", "#ffffffc8", "-pointsize", "19",
           "-annotate", f"{x:+.0f}+154", name, f"PNG32:{path}")
    return path


def screen(name, behind, seconds, layers):
    """A clip of `layers`, over a blurred moment of the film: a picture, when it
    comes, and whether it slides in from the left instead of fading in. An .mp4
    plays from when it comes, and stays on its last frame."""
    path = work / f"{name}.mp4"
    inputs, steps, below = [], [], "back"
    for i, (picture, at, *slides) in enumerate(layers):
        plays = Path(picture).suffix == ".mp4"
        inputs += (["-itsoffset", f"{at:.3f}", "-i", picture] if plays else
                   ["-loop", "1", "-framerate", "60", "-t", f"{seconds:.3f}", "-i", picture])
        slid = any(slides)
        x = f"x='-1920*pow(1-min(1,max(0,(t-{at:.2f})/{ending.SLIDES})),3)':" if slid else ""
        steps.append(f"[{i + 1}:v]format=rgba,fade=in:st={at:.2f}:d={0.02 if slid else 0.25 if plays else 0.5}:alpha=1[l{i}];"
                     f"[{below}][l{i}]overlay={x}{'' if plays else 'shortest=1'}[o{i}];")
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
times = [int(h) * 3600 + int(m) * 60 + int(s) + int(ms) / 1000 for h, m, s, ms in
         re.findall(r"(\d+):(\d+):(\d+),(\d+)", lines)]
starts, ends = times[::2], times[1::2]
end = length(film)
cells = [cell for cell, scene in enumerate(GRID) if scene]
shown = [scene for scene in GRID + THEN if scene]
if len(set(shown)) < len(shown):
    sys.exit("a window is twice in the opening's grid: change GRID or THEN")

# The first windows come up during the first sentence, and turn into others
# during the second. The film is back before the demo's first key.
demo = starts[DEMO - 1] - 1.7
first, second = starts[0] + 0.8, starts[1] + 0.4
up = (starts[1] - 1.2 - first) / len(cells)
turn = (demo - CROSS - 0.9 - second) / len(cells)
spoken = lines.split("\n\n")[1].split("\n", 2)[2]


def said(name):
    """About when the second sentence says `name`: as far into it as in its text."""
    voice = ends[1] - starts[1] - 1  # its subtitle stays a second longer
    return starts[1] + voice * spoken.index(name) / len(spoken) - 0.4


opening = screen("opening", demo, demo, [
    (card(), 0.1),
    *((tile(GRID[cell], cell), first + i * up) for i, cell in enumerate(cells)),
    *((tile(THEN[cell], cell), second + i * turn) for i, cell in enumerate(cells)),
    *((logo(name, i), said(name)) for i, name in enumerate(MADE_WITH))])

text = (Path(__file__).parent / "features/closing.txt").read_text().strip()
voice = work / "closing.mp3"
tts.synthesize(VOICE, text, "en", voice, Path("target/screencasts/tts-cache"))
extra = STARTS + length(voice) + RESTS + FADES


def moment(scene):
    """The whole picture of the film as a scene ends."""
    path = work / f"{scene}-whole.png"
    ffmpeg("-ss", f"{over(scene):.3f}", "-i", film, "-frames:v", "1", path)
    return path


def heard(words):
    """About when the closing's voice says `words`."""
    return CROSS + STARTS - 0.8 + length(voice) * text.index(words) / len(text)


# The tiles come up as they are named, and those that are not before them.
named = {name: heard(words) for name, words in (("Charts", "charts"), ("Maps", "maps"), ("Spreadsheets", "spreadsheets"),
                            ("Audio editing", "audio"), ("Video editing", "video"),
                            (wall.MINE, "create your own"))}
others = [name for name in wall.TILES if name not in named]
step = (min(named.values()) - 1.2) / len(others)
when = {name: 1.0 + i * step for i, name in enumerate(others)} | named
pictures = wall.tiles(moment, work)
more, opens = heard("You can even change"), heard("Simple and Moonframe")

closing = screen("closing", end - 0.1, extra + CROSS, [
    (wall.middle(icon, ending.SITE, work), 0.6),
    *((pictures[name], at) for name, at in sorted(when.items(), key=lambda it: it[1])),
    *((wall.tile(name, moment, work, changed=True), heard("Change them")) for name in wall.CHANGED),
    (pills.film(more, opens - more + 1, heard, work), more),
    *ending.layers(opens, work)])

# Follow the real factory icon as the next chat opens. Zoom the short
# excerpt separately so the rest of the movie stays at its native size.
pin_at = starts[look.number("keep") - 1] + 3.1
pin_end = starts[look.number("release") - 1] - 0.35
span = pin_end - pin_at
ramp = f"min(1,max(0,min(t,{span:.3f}-t)/1.05))"
zoom = f"(1+0.61*(1-cos(PI*{ramp})))"
pin = work / "pin.mp4"
ffmpeg("-ss", f"{pin_at:.3f}", "-t", f"{span:.3f}", "-i", film, "-an", "-vf",
       f"fps=60,setpts=PTS-STARTPTS,scale=w='2*trunc(960*{zoom})':h='2*trunc(540*{zoom})':eval=frame,"
       f"crop=1920:1080:(iw-1920)*0.09:(ih-1080)*0.06,{SAME}",
       "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", pin)

delay = round((end + STARTS) * 1000)
ffmpeg("-i", film, "-i", opening, "-i", closing, "-i", voice, "-i", pin, "-filter_complex", f"""
    [0:v]trim=start={demo - CROSS:.3f},setpts=PTS-STARTPTS,{SAME}[film];
    [1:v]fade=in:d=0.4,{SAME}[opening];
    [2:v]{SAME}[closing];
    [opening][film]xfade=transition=fade:duration={CROSS}:offset={demo - CROSS:.3f},{SAME}[begun];
    [4:v]{SAME},setpts=PTS+{pin_at:.3f}/TB[factory];
    [begun][factory]overlay=eof_action=pass,{SAME}[pinned];
    [pinned][closing]xfade=transition=fade:duration={CROSS}:offset={end - CROSS:.3f},
        fade=out:st={end + extra - FADES - 0.05:.3f}:d={FADES}[v];
    [3:a]loudnorm=I=-16:TP=-1.5,aresample=48000,adelay={delay}|{delay}[last];
    [0:a]aresample=48000,apad=pad_dur={extra:.3f}[talk];
    [talk][last]amix=inputs=2:normalize=0:duration=first[a]""",
       "-map", "[v]", "-map", "[a]", "-t", f"{end + extra:.3f}",
       "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
       "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", out)

# The closing is one continuous reading. Split the subtitles at the pauses
# in Eric's recording so a player doesn't put the whole paragraph on screen.
sentences = re.split(r"(?<=\.) +", text)
pauses = [3.3, 9.1, 12.1, 15.0, 17.7, 26.7, 31.0]
if len(sentences) != len(pauses) + 1 or pauses[-1] >= length(voice):
    sys.exit("Check the closing subtitle times against the new reading")
cues = [lines]
for sentence, start, stop in zip(sentences, [0, *pauses], [*pauses, length(voice)], strict=True):
    times = f"{stamp(end + STARTS + start)} --> {stamp(end + STARTS + stop)}"
    cues.append(f"{len(starts) + len(cues)}\n{times}\n{sentence}")
Path(out).with_suffix(".srt").write_text("\n\n".join(cues) + "\n")
