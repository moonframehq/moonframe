"""What else Simple has, between the wall of components and the ending: a page
of pills that fills faster and faster as the camera pulls back (pills.swift).

Everything a pill says is true of the released app: count the themes in
`assets/themes` and the icons of `types/moonframe.d.luau` again before a new
film. Those in the middle rows come first, and are the ones seen large.
"""
import json
import subprocess
from pathlib import Path

import look

ROOT = Path(__file__).parent / "../../.."
ICONS = [ROOT / "assets/icons", ROOT / "crates/moonframe-rune/icons"]
PAPER, INK, WHITE = "#f4efe2", "#17222b", "#ffffff"
ORANGE, YELLOW, RED = look.STRIPES[2], look.STRIPES[1], look.STRIPES[3]
FILLS = 0.62  # the part of the page's time until the last pill is in

# By rows: what a pill says, its icon, and its color when it stands out.
ROWS = [
    [("Claude", "agent-claude"), ("Codex", "agent-codex"), ("Copilot", "agent-copilot"), ("Gemini", "agent-gemini"),
     ("OpenCode", "agent-opencode"), ("Pi", "agent-pi"), ("Kimi Code", "agent-kimi")],
    [("Follow feeds", "rss"), ("Chat folders", "folder-open"), ("Favorites", "star"), ("Your inbox", "mail"),
     ("Pull requests", "git-pull-request"), ("Issues", "circle-dot")],
    [("Export to SVG", "download"), ("Shared boards", "waypoints"), ("Schedules", "clock"), ("Your location", "map-pin"),
     ("Version history", "history")],
    [("Plugins", "plug"), ("Light and dark", "sun-moon"), ("800+ themes", "palette", ORANGE), ("Memories", "brain"),
     ("Saved UIs", "bookmark"), ("Undo", "undo-2")],
    [("Live reload", "zap"), ("Inspect any element", "mouse-pointer-2", look.BLUE), ("200+ components", "layout-grid", YELLOW),
     ("Search every chat", "search")],
    [("Settings by asking", "sliders-horizontal"), ("Video editor", "film"), ("1,800+ icons", "shapes", RED),
     ("MCP servers", "server"), ("Pins on boards", "pin")],
    [("Map of your agents", "chart-network"), ("Plugins with tools", "wrench"), ("Pop-out windows", "app-window"),
     ("Global shortcut", "keyboard")],
    [("Chats from other apps", "messages-square"), ("Links to your UIs", "link"), ("Teach agents plugins", "graduation-cap"),
     ("Code editor", "file-code")],
    [("Native Rust", "cpu"), ("Luau", "braces"), ("Terminals", "terminal"), ("macOS and Linux", "laptop"),
     ("MIT license", "scale")],
]
# The words of features/closing.txt that make a pill jump.
NAMED = {"800+ themes": "hundreds of themes", "Inspect any element": "an inspector", "Shared boards": "shared boards",
         "Video editor": "a video editor", "Global shortcut": "a shortcut"}


def icon(name, color, work):
    """One of Moonframe's own icons, in a color."""
    source = next((folder / f"{name}.svg" for folder in ICONS if (folder / f"{name}.svg").exists()), None)
    if not source:
        raise SystemExit(f"Moonframe has no icon {name}")
    path = work / f"pill-{name}.svg"
    path.write_text(source.read_text().replace("currentColor", color))
    return str(path)


def film(starts, seconds, heard, work):
    """The page as a clip that starts at `starts` of the closing screen."""
    def pill(words, name, back=WHITE):
        ink = INK if back in (WHITE, YELLOW) else WHITE
        named = heard(NAMED[words]) - starts if words in NAMED else None
        return {"words": words, "icon": icon(name, ink, work), "back": back, "ink": ink, "named": named}

    page, path = work / "pills.json", work / "pills.mp4"
    page.write_text(json.dumps({"paper": PAPER, "seconds": seconds, "fills": seconds * FILLS,
                                "rows": [[pill(*it) for it in row] for row in ROWS]}))
    draws = subprocess.Popen([look.program("pills"), page], stdout=subprocess.PIPE)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", "1920x1080", "-r", "60",
                    "-i", "-", "-c:v", "libx264", "-preset", "veryfast", "-crf", "10", "-pix_fmt", "yuv420p", path],
                   stdin=draws.stdout, check=True)
    draws.stdout.close()
    if draws.wait():
        raise SystemExit("the page of pills was not drawn")
    return path
