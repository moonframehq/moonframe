"""The film's last screen, in the colors of Simple's icon.

It says two things, one after the other, over the icon's stripes: that Simple
is open source, then where to get it, with the address in the widest stripe.
"""
import subprocess

import look

LEFT = 120
STRIPES = [(520, 130), (674, 84), (782, 48), (854, 30)]  # y and height, by color
SITE, CODE = "moonframe.dev/simple", "github.com/moonframehq/moonframe"
SLIDES = 0.8  # a stripe, from the left edge to the right one


def draw(path, base, *args):
    subprocess.run(["magick", "-size", "1920x1080", f"xc:{base}", *map(str, args), f"PNG32:{path}"], check=True)
    return path


def top(name, title, under, work):
    """A line, and a smaller one under it, over the stripes; hides what was there."""
    large = look.text(title, 200, work / f"{name}-1.png", tracking=-0.025, color=look.CREAM)
    small = look.text(under, 50, work / f"{name}-2.png", look.MEDIUM, -0.01, "#d3cfb9")
    return draw(work / f"{name}.png", "none", "-fill", look.BLUE, "-draw", "rectangle 0,0 1920,519",
                large, "-geometry", f"+{LEFT - 12}+134", "-composite",
                small, "-geometry", f"+{LEFT}+390", "-composite")


def layers(opens, available, work):
    """The pictures, when each comes in, and whether it slides in."""
    code = look.text(CODE, 48, work / "code.png", look.BOLD, -0.02, look.CREAM)
    site = look.text(SITE, 88, work / "site.png", look.HEAVY, -0.03, look.BLUE)
    y, high = STRIPES[0]
    stripes = [(draw(work / f"stripe-{i}.png", "none", "-fill", color, "-draw",
                     f"rectangle 0,{y} 1920,{y + high - 1}"), opens + 0.25 + i * 0.12, True)
               for i, (color, (y, high)) in enumerate(zip(look.STRIPES, STRIPES))]
    return [
        (draw(work / "blue.png", look.BLUE), opens, False),
        (top("open", "Open source", "Read it, change it, make it yours. MIT license.", work), opens + 0.15, False),
        *stripes,
        (draw(work / "code-line.png", "none", code, "-geometry", f"+{LEFT}+940", "-composite"), opens + 1.1, False),
        (top("available", "Available today", "On the Moonframe website.", work), available, False),
        (draw(work / "site-line.png", "none", "-gravity", "West",
              site, "-geometry", f"+{LEFT - 4}{y + high // 2 - 540:+}", "-composite"), available + 0.4, False),
    ]
