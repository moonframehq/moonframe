"""Draws img/full/simple.png and img/simple.webp: six of Simple's windows at
once, so the app never looks like only one of them.

    uv run --with pillow website/tools/simple/montage.py DIR   # of cover.mjs
"""
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

SITE = Path(__file__).resolve().parents[2] / "site"
SHOTS = Path(sys.argv[1])
WINDOWS = [SHOTS / f"{name}.png" for name in ("offers", "run", "move", "verbs", "toast")] + [SITE / "simple/trip.png"]
SIZE = (2360, 1520)
COLUMNS, MARGIN, GAP, RADIUS = 2, 56, 44, 18

# Two columns of three, each window cut to the cell from its top left.
width = (SIZE[0] - 2 * MARGIN - (COLUMNS - 1) * GAP) // COLUMNS
rows = len(WINDOWS) // COLUMNS
height = (SIZE[1] - 2 * MARGIN - (rows - 1) * GAP) // rows
sheet = Image.new("RGB", SIZE, "#e9dfc9")
for index, path in enumerate(WINDOWS):
    shot = Image.open(path).convert("RGB")
    shot = shot.resize((width, round(shot.height * width / shot.width)), Image.LANCZOS)
    shot = shot.crop((0, 0, width, height))
    x = MARGIN + index % COLUMNS * (width + GAP)
    y = MARGIN + index // COLUMNS * (height + GAP)
    mask = Image.new("L", SIZE, 0)
    ImageDraw.Draw(mask).rounded_rectangle((x, y, x + width - 1, y + height - 1), RADIUS, fill=255)
    shadow = mask.filter(ImageFilter.GaussianBlur(16)).point(lambda value: value // 5)
    sheet.paste("#3a240f", (0, 8), shadow)
    placed = Image.new("RGB", SIZE)
    placed.paste(shot, (x, y))
    sheet.paste(placed, (0, 0), mask)
sheet.save(SITE / "img/full/simple.png", optimize=True)
sheet.resize((1100, 708), Image.LANCZOS).save(SITE / "img/simple.webp", quality=88)
