"""Draws img/full/simple.png and img/simple.webp: four of Simple's windows at
once, so the app never looks like only one of them. They are the pictures on
its page, taken from the film.

    uv run --with pillow website/tools/simple/montage.py
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

SITE = Path(__file__).resolve().parents[2] / "site"
WINDOWS = [SITE / f"simple/{name}.webp" for name in ("rent", "project", "toast", "trip")]
SIZE = (2360, 1475)
COLUMNS, MARGIN, GAP, RADIUS = 2, 56, 44, 18

width = (SIZE[0] - 2 * MARGIN - (COLUMNS - 1) * GAP) // COLUMNS
height = width * 9 // 16
rows = len(WINDOWS) // COLUMNS
top = (SIZE[1] - rows * height - (rows - 1) * GAP) // 2
sheet = Image.new("RGB", SIZE, "#e9dfc9")
for index, path in enumerate(WINDOWS):
    shot = Image.open(path).convert("RGB").resize((width, height), Image.LANCZOS)
    x = MARGIN + index % COLUMNS * (width + GAP)
    y = top + index // COLUMNS * (height + GAP)
    mask = Image.new("L", SIZE, 0)
    ImageDraw.Draw(mask).rounded_rectangle((x, y, x + width - 1, y + height - 1), RADIUS, fill=255)
    shadow = mask.filter(ImageFilter.GaussianBlur(16)).point(lambda value: value // 4)
    sheet.paste("#3a240f", (0, 8), shadow)
    placed = Image.new("RGB", SIZE)
    placed.paste(shot, (x, y))
    sheet.paste(placed, (0, 0), mask)
sheet.save(SITE / "img/full/simple.png", optimize=True)
sheet.resize((1100, 1100 * SIZE[1] // SIZE[0]), Image.LANCZOS).save(SITE / "img/simple.webp", quality=88)
