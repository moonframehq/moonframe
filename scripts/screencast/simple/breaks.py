#!/usr/bin/env python3
"""Puts the chapters' titles and the six desktops in the film:

  breaks.py SKILL_DIR IN.mp4 OUT.mp4

Titles get a short pause before the opening words of each chapter. The six desktops (together.py) are one of the
chapters. The subtitles beside IN are moved along, and written beside OUT,
which also has its chapters marked for players that list them.
"""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import cards
import look
import together

VOICE = "elevenlabs:eric"

# What comes before a scene, by its name: titles, and the six desktops.
SIX = object()
BREAKS = {
    "factory": ["Agent-controlled UI"],
    "rent": ["Change the UI"],
    "trip": [SIX, "Plan a trip"],
    "order": ["Bakery orders"],
    "website": ["Build a website"],
    "crew-on": ["Plugins and tools"],
    "connections": ["Connections"],
    "news": ["Every day"],
}
PAUSE = 2.75  # hold the picture before the chapter's first words
SHOWN = 5.6  # a title, with its fades
FADE = 0.85
RISES = 36  # how far a title comes from, in pixels
EARLY = 0.15
AFTER = 1.0  # what a subtitle lasts after its voice


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, args)], check=True)


def seconds(stamp):
    h, m, s, ms = map(int, re.split("[:,]", stamp))
    return h * 3600 + m * 60 + s + ms / 1000


def stamp(at):
    ms = round(at * 1000)
    return f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"


def blurred(film, at, path):
    """A moment of the film, out of focus and dark enough for a white title."""
    ffmpeg("-ss", f"{at:.3f}", "-i", film, "-frames:v", "1", "-vf",
           "format=gbrp,gblur=sigma=130:steps=3,colorlevels=romax=0.5:gomax=0.5:bomax=0.5,"
           "format=yuv444p,noise=alls=3,format=rgb24", path)


def shade(path):
    """What darkens the bottom of the picture, for the title to be read."""
    subprocess.run(["magick", "-size", "1920x1080", "xc:black", "(", "-size", "1920x1080", "gradient:black-white",
                    "-level", "12%,100%", "-evaluate", "multiply", "0.94", ")", "-alpha", "off",
                    "-compose", "CopyOpacity", "-composite", f"PNG32:{path}"], check=True)
    return path


def title(words, work, path):
    """A chapter's title at the bottom left, under a line of the icon's colors."""
    line = []
    for at, color in enumerate(look.STRIPES):
        x = 118 + at * 54
        line += ["-fill", color, "-draw", f"roundrectangle {x},764 {x + 45},772 4,4"]
    drawn = look.text(words, 168, work / "words.png")
    subprocess.run(["magick", "-size", "1920x1080", "xc:none", *line,
                    drawn, "-geometry", "+104+786", "-composite", f"PNG32:{path}"], check=True)
    return path


skill, film, out = sys.argv[1:4]
sys.path.insert(0, skill + "/scripts")
import tts  # noqa: E402

entries = [entry.split("\n", 2) for entry in Path(film).with_suffix(".srt").read_text().strip().split("\n\n")]
times = [[seconds(at) for at in entry[1].split(" --> ")] for entry in entries]

with tempfile.TemporaryDirectory() as folder:
    work = Path(folder)
    text = (together.HERE / "features/together.txt").read_text().strip()
    dark = shade(work / "shade.png")
    voice = work / "voice.mp3"
    tts.synthesize(VOICE, text, "en", voice, Path("target/screencasts/tts-cache"))

    inputs, parts, steps, marks = ["-i", film, "-i", voice], [], [], [(0.0, "Simple")]
    moved, spoken, before, below = 0.0, None, 0.0, "base"
    shifts = []  # how much later the film is, from each scene on
    for scene, items in sorted((look.number(name), items) for name, items in BREAKS.items()):
        said = times[scene - 2][1] - AFTER  # by the scene before
        cut = max(times[scene - 1][0] - EARLY, said + 0.1)
        times[scene - 2][1] = min(times[scene - 2][1], cut)
        back = work / f"{scene}.png"
        blurred(film, cut, back)
        at = cut + moved  # where this break is in the finished film
        begun = at
        for item in items:
            number = len(inputs) // 2
            if item is SIX:
                clip = work / "six.mp4"
                lasts = together.wall(back, clip, work)
                spoken = begun + together.STARTS
                if together.STARTS + together.length(voice) + 0.8 > lasts:
                    sys.exit(f"features/together.txt takes {together.length(voice):.1f} s, too long for {lasts:.1f}")
                inputs += ["-i", clip]
                steps.append(f"[{number}:v]fps=60,format=yuva420p,fade=in:d={FADE}:alpha=1,"
                             f"fade=out:st={lasts - FADE:.3f}:d={FADE}:alpha=1,setpts=PTS-STARTPTS+{begun:.3f}/TB[c{number}];"
                             f"[{below}][c{number}]overlay=eof_action=pass[o{number}];")
                below = f"o{number}"
                begun += lasts
            else:
                words = title(item, work, work / f"{scene}-title.png")
                marks.append((begun, item))
                # Defocus before the pause, then reveal the moving demo under the title.
                for layer, late, until in ((back, -FADE, PAUSE + FADE), (dark, 0.0, SHOWN), (words, 0.12, SHOWN)):
                    number = len(inputs) // 2
                    inputs += ["-i", layer]
                    since = begun + late
                    rises = f"y='{RISES}*pow(1-min(1,max(0,(t-{since:.3f})/1.05)),3)'" if layer is words else "y=0"
                    steps.append(f"[{number}:v]loop=loop=-1:size=1,setpts=N/60/TB,fps=60,trim=duration={until - late:.3f},format=rgba,"
                                 f"fade=in:d={FADE}:alpha=1,fade=out:st={until - late - FADE:.3f}:d={FADE}:alpha=1,"
                                 f"setpts=PTS-STARTPTS+{since:.3f}/TB[c{number}];"
                                 f"[{below}][c{number}]overlay=x=0:{rises}:eof_action=pass[o{number}];")
                    below = f"o{number}"
                begun += PAUSE
        held = round((begun - at) * 60) / 60  # whole pictures, or the sound drifts
        parts.append((before, cut, held))
        before, moved = cut, moved + held
        shifts.append((scene, moved))
    parts.append((before, together.length(film), 0.0))

    # Follow the narration's offsets, including the six-desktop interlude.
    def onset(name):
        scene = look.number(name)
        return times[scene - 1][0] + max((by for n, by in shifts if n <= scene), default=0)

    # Hold the enlarged factory icon until the release diagram covers it.
    frame = work / "pinned.png"
    ffmpeg("-ss", f"{times[look.number('keep') - 1][0] + 4.23:.3f}", "-i", film, "-frames:v", "1", frame)
    focus = onset("keep") + 4.05
    overlays = [(cards.shortcut(work, frame), focus, onset("release") + 0.25 - focus)]
    # Label the three real chats. Keep both the typing and submitted prompt visible.
    jobs = [("Run the tests", -0.25, 3.65), ("Write the release notes", 3.95, 4.45),
            ("Review the fixes", 8.95, 5.15)]
    for index, (task, offset, span) in enumerate(jobs, 1):
        overlays.append((cards.assignment(work, index, task), onset("parts") + offset, span))
    for name in cards.CARDS:
        scene = look.number(name)
        shift = max((by for n, by in shifts if n <= scene), default=0)
        start = times[scene - 1][0] + shift
        image = cards.draw(name, work)
        # Keep the assignment diagram entirely ahead of the first prompt.
        start -= 0.35
        following = scene - 1 + len(look.LINES[name])
        duration = times[following][0] + shift - start - (1.95 if name == "release" else EARLY)
        overlays.append((image, start, duration))
    for image, start, duration in overlays:
        number = len(inputs) // 2
        inputs += ["-i", image]
        steps.append(f"[{number}:v]loop=loop=-1:size=1,setpts=N/60/TB,fps=60,trim=duration={duration:.3f},"
                     f"format=rgba,fade=in:d=0.25:alpha=1,fade=out:st={duration - 0.25:.3f}:d=0.25:alpha=1,"
                     f"setpts=PTS-STARTPTS+{start:.3f}/TB[c{number}];"
                     f"[{below}][c{number}]overlay=eof_action=pass[o{number}];")
        below = f"o{number}"

    # Leave gaps in video timestamps and repeat the last frame in each gap.
    # Keep the audio cuts on the same frames and fill each gap with silence.
    same = "fps=60,format=yuv420p,setsar=1"
    gaps = "".join(f"+{round(held * 60)}*gte(N,{round(cut * 60)})" for _, cut, held in parts if held)
    graph = [f"[0:v]{same},settb=1/60,setpts='N{gaps}',fps=60[base];",
             f"[0:a]aresample=48000,aformat=channel_layouts=stereo,asplit={len(parts)}"
             + "".join(f"[a{i}]" for i in range(len(parts))) + ";"]
    for i, (start, end, held) in enumerate(parts):
        start, end = round(start * 60) / 60, round(end * 60) / 60
        graph.append(f"[a{i}]atrim=start={start:.5f}:end={end:.5f},asetpts=PTS-STARTPTS,"
                     f"apad=pad_dur={held:.5f}[s{i}];")
    graph.append("".join(f"[s{i}]" for i in range(len(parts)))
                 + f"concat=n={len(parts)}:v=0:a=1[talk];")
    graph += steps
    late = round(spoken * 1000)
    graph.append(f"[1:a]loudnorm=I=-16:TP=-1.5,aresample=48000,aformat=channel_layouts=stereo,adelay={late}:all=1[said];"
                 f"[talk][said]amix=inputs=2:normalize=0:duration=first[a];[{below}]{same}[v]")

    total = together.length(film) + moved
    # Keep navigation points for the release and the map without interrupting the story.
    for name, title_text in (("release", "Ship 2.0"), ("agents-map", "All your agents")):
        marks.append((onset(name), title_text))
    marks.sort()
    listed = work / "chapters.txt"
    listed.write_text(";FFMETADATA1\n" + "".join(
        f"[CHAPTER]\nTIMEBASE=1/1000\nSTART={round(at * 1000)}\nEND={round(until * 1000)}\ntitle={name}\n"
        for (at, name), until in zip(marks, [at for at, _ in marks[1:]] + [total])))
    ffmpeg(*inputs, "-f", "ffmetadata", "-i", listed, "-filter_complex", "".join(graph),
           "-map", "[v]", "-map", "[a]", "-map_chapters", len(inputs) // 2, "-t", f"{total:.3f}",
           "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
           "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", out)

    lines = [(spoken, spoken + together.length(voice), text)]
    for number, ((start, end), entry) in enumerate(zip(times, entries), 1):
        shift = max((by for scene, by in shifts if scene <= number), default=0.0)
        lines.append((start + shift, end + shift, entry[2]))
    Path(out).with_suffix(".srt").write_text("\n\n".join(
        f"{number}\n{stamp(start)} --> {stamp(end)}\n{words}"
        for number, (start, end, words) in enumerate(sorted(lines), 1)) + "\n")
    for at, name in marks:
        print(f"{int(at) // 60}:{int(at) % 60:02} {name}")
