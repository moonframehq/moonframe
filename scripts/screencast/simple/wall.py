"""The closing screen: a wall of Moonframe's components around Simple's icon.

Each tile is the real component, drawn by a build of Moonframe with the
`capture` feature from the component's own demo, except the map and the
diagram, which are cut out of the film. `tiles` draws them all, each as big
as the film with its place filled.
"""
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import look

HERE = Path(__file__).parent
ROOT = HERE / "../../.."
APP = ROOT / "target/release/moonframe"
FONT = "/System/Library/Fonts/SFNS.ttf"

COLUMNS, ROWS, GAP, EDGE = 8, 5, 18, 48
WIDTH, HEIGHT = 1920, 1080

# What a pill says: where the tile is (column, row, columns, rows), the
# demo it is drawn from and how wide in points, or the scene of the film,
# and the part of that picture shown (x, y, width; the height follows).
TILES = {
    "Audio editing": ((0, 0, 3, 2), ("waveform-editor", 760), (24, 24, 1490)),
    "Photos": ((3, 0, 2, 1), ("image-viewer", 600), (190, 250, 640)),
    "Video editing": ((5, 0, 3, 2), ("video-timeline", 720), (32, 32, 1400)),
    "Color": ((3, 1, 1, 1), ("curve-editor", 360), (24, 96, 480)),
    "Scopes": ((4, 1, 1, 1), ("vectorscope", 360), (0, 24, 570)),
    "Maps": ((0, 2, 2, 2), "trip", (640, 330, 500)),
    "Calendars": ((6, 2, 2, 2), ("week-calendar", 900), (24, 24, 1380)),
    "Spreadsheets": ((2, 3, 2, 1), ("spreadsheet", 600), (20, 100, 1240)),
    "Your own": ((4, 3, 2, 1), ("your-own", 600), (6, 0, 1252)),
    "Planning": ((0, 4, 2, 1), ("gantt", 760), (32, 32, 1200)),
    "Charts": ((2, 4, 2, 1), ("spotlight-bars", 600), (40, 108, 1190)),
    "Emoji": ((4, 4, 1, 1), ("emoji-picker", 360), (24, 190, 590)),
    "Controls": ((5, 4, 1, 1), ("slider", 360), (0, 14, 632)),
    "Diagrams": ((6, 4, 2, 1), "order-text", (258, 394, 974)),
}
# What a tile turns into, in its place.
CHANGED = {"Charts": (("charts-changed", 600), (32, 60, 1200))}
MINE = "Your own"  # the one whose pill stands out: no component draws it


def box(place):
    """A place of the wall in the film's pixels: x, y, width, height."""
    column, row, columns, rows = place
    wide = (WIDTH - 2 * EDGE - (COLUMNS - 1) * GAP) / COLUMNS
    high = (HEIGHT - 2 * EDGE - (ROWS - 1) * GAP) / ROWS
    return (round(EDGE + column * (wide + GAP)), round(EDGE + row * (high + GAP)),
            round(columns * wide + (columns - 1) * GAP), round(rows * high + (rows - 1) * GAP))


def drawn(demo, width, work):
    """A picture of a component's demo, in dark, at twice its size in points."""
    source = HERE / "windows" / f"{demo}.luau"
    if not source.exists():
        text = (ROOT / "app/components/demos" / f"{demo}.luau").read_text()
        source = work / f"{demo}.luau"
        source.write_text(f"""local mod = function(it) return it end
local function demo()
{text}
end
return {{ ask = "a tile", variants = {{ {{ name = "tile", width = {width}, body = function(app)
	local it = demo()
	return it.view(it.init and it.init(nil, app, {{}}) or {{}}, app, {{}})
end }} }} }}
""")
    out = work / demo
    done = subprocess.run([APP, "mockup", "render", source, "--out", out, "--dark"],
                          capture_output=True, text=True)
    pictures = sorted(out.glob("*.png"))
    if done.returncode or not pictures:
        raise SystemExit(f"{demo} was not drawn; build Moonframe with the `capture` feature "
                         f"(README.md)\n{(done.stdout + done.stderr)[-2000:]}")
    return pictures[0]


def tile(name, scene, work, changed=False):
    """A tile in its place, with its pill. `scene` gives a scene's picture."""
    place, source, part = TILES[name]
    if changed:
        source, part = CHANGED[name]
    left, top, across = part
    back, ink, edge = ("white", "#111114", "#ffffffb0") if name == MINE else ("#1c1c20e6", "white", "#ffffff30")
    x, y, w, h = box(place)
    picture = scene(source) if isinstance(source, str) else drawn(*source, work)
    path = work / f"tile-{name.replace(' ', '-')}{'-changed' if changed else ''}.png"
    pill = 24 + int(subprocess.run(
        ["magick", "-font", FONT, "-pointsize", "16", f"label:{name}", "-format", "%w", "info:"],
        check=True, capture_output=True, text=True).stdout)
    subprocess.run([
        "magick", "-size", f"{WIDTH}x{HEIGHT}", "xc:none",
        "(", "-size", f"{w}x{h}", "xc:#0b0b0d",
        "(", picture, "-crop", f"{across}x{round(across * h / w)}+{left}+{top}", "+repage",
        "-filter", "Lanczos", "-resize", f"{w}x", ")", "-composite",
        "-fill", back, "-stroke", "#ffffff38", "-strokewidth", "1",
        "-draw", f"roundrectangle 10,{h - 38} {10 + pill},{h - 10} 14,14", "-stroke", "none",
        "-font", FONT, "-pointsize", "16", "-fill", ink, "-gravity", "NorthWest",
        "-annotate", f"+22+{h - 31}", name,
        "(", "-size", f"{w}x{h}", "xc:none", "-fill", "white",
        "-draw", f"roundrectangle 0,0 {w - 1},{h - 1} 20,20", ")",
        "-compose", "DstIn", "-composite", "-compose", "Over",
        "-fill", "none", "-stroke", edge, "-strokewidth", "2",
        "-draw", f"roundrectangle 1,1 {w - 2},{h - 2} 20,20", ")",
        "-geometry", f"+{x}+{y}", "-composite", f"PNG32:{path}"], check=True)
    return path


def tiles(scene, work):
    """Every tile's picture, by name."""
    with ThreadPoolExecutor(4) as pool:
        return dict(zip(TILES, pool.map(lambda name: tile(name, scene, work), TILES)))


def middle(icon, address, work):
    """What the wall is around: the icon beside the name and the address."""
    x, y, w, h = box((2, 2, 4, 1))
    path = work / "middle.png"
    left = x + w // 2 - 236
    subprocess.run([
        "magick", "-size", f"{WIDTH}x{HEIGHT}", "xc:none",
        "(", icon, "-resize", "150x150", ")", "-geometry", f"+{left}+{y + (h - 150) // 2}", "-composite",
        look.text("Simple", 72, work / "wall-name.png"), "-geometry", f"+{left + 178}+{y + 22}", "-composite",
        "-font", FONT, "-gravity", "NorthWest", "-fill", "#ffffffc8", "-pointsize", "28", "-annotate", f"+{left + 183}+{y + 112}", address,
        f"PNG32:{path}"], check=True)
    return path
