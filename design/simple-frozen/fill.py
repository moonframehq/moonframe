"""Puts the pictures into the rendered mockups, where mockups.luau left a key
colour (255, 0, k): fill.py PICTURES PAGE. Needs numpy, scipy and Pillow."""
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage

KEYS = {"a": 20, "b": 40, "c": 60, "d": 80, "e": 100, "f": 120, "g": 140}
pictures, page = map(Path, sys.argv[1:3])
for shot in sorted(page.glob("*.png")):
    pixels = np.asarray(Image.open(shot).convert("RGB")).astype(np.float32)
    drawn = pixels.copy()
    dark = "-dark" if shot.stem.endswith("-dark") else ""
    red, green, blue = pixels[..., 0], pixels[..., 1], pixels[..., 2]
    # A shadow over the key darkens all of it alike, so the ratio still tells.
    keyed = (green < 12) & (red > 90)
    count = 0
    for letter, key in KEYS.items():
        labels, _ = ndimage.label(keyed & (np.abs(blue / np.maximum(red, 1) * 255 - key) < 8), np.ones((3, 3)))
        source = Image.open(pictures / f"{letter}{dark}.png").convert("RGB")
        # The renderer pads each picture by 16 points a side.
        scale = source.width / 592
        source = source.crop((round(16 * scale), round(16 * scale), round(576 * scale), round(536 * scale)))
        for index, box in enumerate(ndimage.find_objects(labels), 1):
            top, left, bottom, right = box[0].start, box[1].start, box[0].stop, box[1].stop
            if right - left < 60 or bottom - top < 40:
                continue
            count += 1
            width = right - left
            fitted = source.resize((width, round(width * 520 / 560)), Image.LANCZOS)
            put = np.asarray(fitted).astype(np.float32)[: bottom - top]
            area = (slice(top, top + put.shape[0]), slice(left, right))
            near = ndimage.binary_dilation(labels[area] == index, iterations=2)
            old = pixels[area]
            # How much of the key shows: the rest is a shadow or an edge.
            part = np.clip((old[..., 0] - old[..., 1]) / 255, 0, 1)[..., None]
            rest = old - part * np.array([255, 0, key], np.float32)
            drawn[area] = np.where(near[..., None], np.clip(part * put + rest, 0, 255), drawn[area])
    Image.fromarray(drawn.astype(np.uint8)).save(shot, optimize=True)
    print(shot.name, count, "pictures")
