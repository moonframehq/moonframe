#!/usr/bin/env python3
"""Six desktops side by side, each building the window it was asked for:

  together.py SKILL_DIR MACHINE

films them one after the other, into target/film/together/. They play at the
same time in the film, where breaks.py puts them, while features/together.txt
is spoken.
"""
import json
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).parent
TAKE = Path("target/film/together")
FONT = "/System/Library/Fonts/SFNS.ttf"

# What each is asked, and how its Mac looks (desktop.sh): they are small in the
# film, so they differ in color, in layout and in where the chat is.
DESKTOPS = [
    ("Show me the planets at their real size.", "dark", "iMac Purple.heic"),
    ("Make a poster for our gig.", "light", "iMac Yellow.heic"),
    ("Give me a chess puzzle.", "dark", "iMac Green.heic"),
    ("Where do I see cherry blossoms in Tokyo?", "light", "iMac Blue.heic"),
    ("Teach me a few jazz chords.", "dark", "iMac Orange.heic"),
    ("Show me my café's sales.", "light", "iMac Pink.heic"),
]
RESET, PLAYS = 11, 15.0  # seconds each is filmed for: starting over, and shown

STARTS = 0.9  # the voice, after the first picture
STAGGER = 0.35  # between a desktop's start and the next one's
WIDE, HIGH, GAP, PROMPT = 590, 332, 34, 46


def record(skill, machine):
    sys.argv[1:] = [skill, "together.json"]  # film.py takes the skill's folder from here
    import film
    screencast = film.screencast
    screencast.pull = film.pull
    screencast.CONFIG = screencast.load_config(HERE / "screencast.config.json")
    screencast.VARIANT = "default"
    TAKE.mkdir(parents=True, exist_ok=True)
    segments = []
    for prompt, look, picture in DESKTOPS:
        segments += [{"actions": [["exec", f'sh "$HOME/film/desktop.sh" {look} "{picture}"'], ["hover", 1595, 60]],
                      "hold": RESET},
                     {"actions": [["wait", 0.6], ["type", prompt], ["wait", 0.3], ["key", "return"]],
                      "hold": PLAYS}]
    spec = {"id": "together", "segments": segments,
            "setup": [["exec", 'sh "$HOME/film/reset.sh"'], ["key", "ctrl+fn+f"], ["wait", 1]],
            "refront": [["exec", 'sh "$HOME/film/reset.sh"']],
            "teardown": [["exec", 'sh "$HOME/film/desktop.sh" dark']]}
    path = TAKE / "together.json"
    path.write_text(json.dumps(spec))
    sys.argv[1] = str(path)  # where film.pull reads how long the take should be
    starts = screencast.record(spec, machine, [part["hold"] for part in segments], TAKE)
    # Starting over closes the window, which says how late the times are.
    lags = [film.changed(TAKE / "screen.mov", at) for at in starts[0::2]]
    lag = statistics.median(lag for lag in lags if lag is not None)
    begins = [at + lag for at in starts[1::2]]
    (TAKE / "begins.json").write_text(json.dumps(begins))
    print(f"desktops begin at {[round(at, 1) for at in begins]}, {lag:+.2f} s from their times")


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, args)], check=True)


def length(path):
    return float(subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(path)],
        check=True, capture_output=True, text=True).stdout)


def place(index):
    """Where a desktop is, in the film's pixels."""
    left = (1920 - 3 * WIDE - 2 * GAP) // 2
    top = (1080 - 2 * (HIGH + PROMPT) - GAP) // 2
    return left + index % 3 * (WIDE + GAP), top + index // 3 * (HIGH + PROMPT + GAP)


def front(work):
    """What is over the desktops: round corners, thin edges, and their prompts."""
    shapes, edges, words = [], [], []
    for index, (prompt, _, _) in enumerate(DESKTOPS):
        x, y = place(index)
        box = f"roundrectangle {x},{y} {x + WIDE - 1},{y + HIGH - 1} 14,14"
        shapes += ["-draw", box]
        edges += ["-draw", box]
        words += ["-annotate", f"{x + WIDE / 2 - 960:+.0f}+{y + HIGH + 12}", prompt]
    mask, over = work / "mask.png", work / "over.png"
    subprocess.run(["magick", "-size", "1920x1080", "xc:black", "-fill", "white", *shapes, str(mask)], check=True)
    subprocess.run(["magick", "-size", "1920x1080", "xc:none", "-fill", "none", "-stroke", "#ffffff50",
                    "-strokewidth", "2", *edges, "-stroke", "none", "-fill", "#ffffffe6", "-font", FONT,
                    "-pointsize", "23", "-gravity", "North", *words, f"PNG32:{over}"], check=True)
    return mask, over


def wall(back, clip, work):
    """Writes the desktops playing over the picture `back`; for how long."""
    begins = json.loads((TAKE / "begins.json").read_text())
    shown = PLAYS - 3.5  # they are built by then
    lasts = shown + (len(DESKTOPS) - 1) * STAGGER + 0.8
    mask, over = front(work)
    inputs, steps, below = [], [], "back"
    for index, begin in enumerate(begins):
        inputs += ["-ss", f"{begin:.3f}", "-t", f"{shown:.3f}", "-i", TAKE / "screen.mov"]
        x, y = place(index)
        steps.append(f"[{index}:v]setpts=PTS-STARTPTS,fps=60,scale={WIDE}:{HIGH}:flags=lanczos,"
                     f"tpad=start_mode=clone:start_duration={index * STAGGER:.2f}:stop_mode=clone:stop_duration=20"
                     f"[d{index}];[{below}][d{index}]overlay={x}:{y}[o{index}];")
        below = f"o{index}"
    count = len(begins)
    for picture in (back, mask, over):
        inputs += ["-loop", "1", "-framerate", "60", "-i", picture]
    ffmpeg(*inputs, "-filter_complex", f"""
        [{count}:v]format=yuv420p,split[back][rest];
        {"".join(steps)}
        [{count + 1}:v]format=gray[mask];[{below}]format=yuva420p[top];[top][mask]alphamerge[cut];
        [rest][cut]overlay[all];[all][{count + 2}:v]overlay,format=yuv420p,setsar=1[v]""",
           "-map", "[v]", "-t", f"{lasts:.3f}", "-r", "60",
           "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", clip)
    return lasts


if __name__ == "__main__":
    record(*sys.argv[1:])
