"""Two GTK3 adapters. The worker owns both models, commands and the note."""
import json
import math
import os
import sys
from functools import lru_cache

import gi
from PIL import Image, ImageDraw

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk

studio = sys.argv[1] == "studio"
window = Gtk.Window()
window.set_title("Studio" if studio else "Artwork")
window.set_default_size(640, 720)
window.set_decorated(False)
window.connect("destroy", Gtk.main_quit)
canvas = Gtk.Fixed()
window.add(canvas)
css = Gtk.CssProvider()
css.load_from_data(b"""
window { background: #142832; }
window#paper { background: #f4ecda; }
label { color: #f4ecda; font: 15px Sans; }
#paper label { color: #142832; }
#paper button label { color: #fff4d9; }
#paper #accent label, #accent label { color: #142832; }
#kicker, #paper #kicker { color: #dd6543; font: bold 14px Monospace; }
#title { font: bold 33px Serif; }
#small { font: 14px Monospace; }
#paper #cover { color: #fff4d9; font: bold 31px Serif; }
#paper #edition { color: #fff4d9; font: bold 12px Monospace; }
button, entry { background: #25434c; color: #fff4d9; border: 0;
    border-radius: 6px; padding: 0; min-height: 0; min-width: 0;
    box-shadow: none; text-shadow: none; font: bold 13px Sans; }
button:hover { background: #376471; }
#accent { background: #f27c52; color: #142832; }
entry { background: #fffaf0; color: #142832; padding: 0 10px;
    font: 17px Serif; border: 1px solid #ccbea2; }
entry:focus { border: 1px solid #dd6543; }
""")
Gtk.StyleContext.add_provider_for_screen(window.get_screen(), css, 600)
if not studio:
    window.set_name("paper")


def trace(line):
    os.write(2, (sys.argv[1] + " " + line + "\n").encode())


def send(key, value=""):
    print(json.dumps(dict(key=key, value=value)), flush=True)


def place(widget, x, y, w, h):
    widget.set_size_request(w, h)
    canvas.put(widget, x, y)
    widget.show()
    return widget


def label(x, y, width, name="", height=24):
    widget = Gtk.Label(xalign=0)
    widget.set_name(name)
    return place(widget, x, y, width, height)


@lru_cache(maxsize=3)
def illustration(mode):
    # Pre-render sleeve geometry once per layout. No frame clock.
    width, height = (420, 102) if studio else (282, 282)
    image = Image.new("RGB", (width * 3, height * 3), "#142832" if studio else "#144452")
    brush = ImageDraw.Draw(image)
    if studio:
        for i in range(104):
            amp = int(12 + 104 * abs(math.sin(i * .21) * math.cos(i * .073)))
            x = 12 * i
            brush.rounded_rectangle((x, 153-amp, x+6, 153+amp), 3,
                                    "#f27c52" if i < 52 else "#88cabe")
    else:
        cx = 585 if mode == "original" else 246
        brush.ellipse((cx-167, 188, cx+167, 522), "#ff9159")
        for i, color in enumerate(["#75b7a5", "#408a85", "#245e69", "#12313f"]):
            pts = [(x, 463+i*72+int(58*math.sin(x*.006+i*1.4))) for x in range(848)]
            brush.polygon(pts + [(847, 847), (0, 847)], color)
            for row in range(5):
                brush.line([(x, y+row*11) for x, y in pts], "#e9dbb0", 1)
        brush.rectangle((26, 26, 819, 819), outline="#ead9ac", width=2)
    image = image.resize((width, height), Image.Resampling.LANCZOS)
    return GdkPixbuf.Pixbuf.new_from_bytes(GLib.Bytes.new(image.tobytes()),
                                           GdkPixbuf.Colorspace.RGB, False, 8,
                                           width, height, width * 3)


# The only public data-device format is a single opaque selection ticket.
targets = [Gtk.TargetEntry.new("application/x-meridian-recording", 0, 0)]
ticket = None
sent = False


def begin(*_):
    global sent
    sent = False
    trace("drag begin")


def provide(widget, context, data, info, timestamp):
    global sent
    if ticket:
        data.set(data.get_target(), 8, ticket.encode("ascii"))
        sent = True
        trace("ticket sent")


def end(*_):
    if not sent:
        trace("drag cancelled")
        send("cancel")


def receive(widget, context, x, y, data, info, timestamp):
    raw = data.get_data() or b""
    valid = len(raw) == 36 and raw.isascii()
    if valid:
        send("drop", raw.decode("ascii"))
        trace(f"ticket received at {x},{y}")
    Gtk.drag_finish(context, valid, False, timestamp)


heading = label(28, 18, 310, "kicker")
area = place(Gtk.EventBox(), 28, 62, 420 if studio else 282, 102 if studio else 282)
image = Gtk.Image()
updating = False
layout = None
document_version = None
local_edits = 0
if studio:
    area.add(image)
    image.show()
    title = label(484, 60, 300, "title", 44)
    status = label(486, 112, 300)
    position = label(486, 144, 260, "small")
    area.connect("drag-begin", begin)
    area.connect("drag-data-get", provide)
    area.connect("drag-end", end)
    image.set_from_pixbuf(illustration("wave"))
else:
    area.drag_dest_set(Gtk.DestDefaults.ALL, targets, Gdk.DragAction.COPY)
    area.connect("drag-data-received", receive)
    # Overlay labels on the cover without intercepting the drop.
    overlay = Gtk.Overlay()
    overlay.add(image)
    area.add(overlay)
    for text, top, style in [("", 19, "cover"), ("MERIDIAN     /     07", 235, "edition")]:
        caption = Gtk.Label(label=text)
        if style == "cover":
            cover = caption
        caption.set_name(style)
        caption.set_halign(Gtk.Align.START)
        caption.set_valign(Gtk.Align.START)
        caption.set_margin_start(22)
        caption.set_margin_top(top)
        overlay.add_overlay(caption)
        overlay.set_overlay_pass_through(caption, True)
    overlay.show_all()
    title = label(336, 64, 275, "title", 44)
    position = label(338, 116, 270, "small")
    status = label(338, 238, 280, "kicker")
    entry = place(Gtk.Entry(), 336, 270, 274, 44)
    entry.set_max_length(180)
    entry.set_placeholder_text("Sleeve note")

    def edit(field):
        global local_edits
        if not updating:
            local_edits += 1
            send("edit", field.get_text())
            trace(f"edit sent {local_edits}")

    entry.connect("changed", edit)

# Positions keyed by the action of each current Luau button.
slots = {}
for keys, rect in [
    ("choose cancel", (840, 88, 128, 44)),
    ("pause resume show detach", (840, 88, 128, 44) if studio else (336, 157, 132, 36)),
    ("seek", (984, 88, 128, 44) if studio else (478, 157, 132, 36)),
    ("hide", (336, 199, 132, 32)), ("close", (478, 199, 132, 32)),
    ("preview approve undo", (28, 364, 144, 40)), ("decline", (180, 364, 130, 40)),
    ("check copy", (336, 364, 132, 40)), ("reload", (478, 364, 132, 40)),
]:
    for key in keys.split():
        slots[key] = rect
buttons = {}


def draw(view):
    global ticket, updating, layout, document_version
    text = view["text"]
    heading.set_text(text[0])
    position.set_text(text[3])
    if studio:
        title.set_text(text[2])
        status.set_text(text[1])
        if ticket != view["ticket"]:
            ticket = view["ticket"]
            if ticket:
                area.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, targets, Gdk.DragAction.COPY)
            else:
                area.drag_source_unset()
    else:
        if layout != text[2]:
            layout = text[2]
            image.set_from_pixbuf(illustration(layout))
        title.set_text(text[1])
        cover.set_text("SIDE A" if text[1] == "Drop recording" else text[1].upper())
        status.set_text("NOTE   /   " + text[4].upper())
        # A check can replace text without changing its status. Ignore
        # replies overtaken by local keystrokes, including reload replies.
        if document_version != view["document_version"]:
            document_version = view["document_version"]
            if view["edits"] == local_edits and entry.get_text() != view["note"]:
                updating = True
                try:
                    entry.set_text(view["note"])
                finally:
                    updating = False
    for key in buttons.keys() - view["buttons"].keys():
        buttons.pop(key).destroy()
    for key, caption in view["buttons"].items():
        if key not in buttons:
            button = Gtk.Button(label=caption)
            button.set_focus_on_click(False)
            if key in ("pause", "resume", "choose", "approve", "copy"):
                button.set_name("accent")
            button.connect("clicked", lambda _, action=key: send(action))
            buttons[key] = place(button, *slots[key])
    if not window.get_visible():
        window.show_all()
        if not studio:
            entry.grab_focus()
    trace("view " + json.dumps([text, sorted(buttons), view["note"],
                               None if studio else entry.get_text()]))


pending = b""


def incoming(fd, condition):
    global pending
    chunk = os.read(fd, 65536)
    if not chunk:
        Gtk.main_quit()
        return False
    pending += chunk
    while b"\n" in pending:
        line, pending = pending.split(b"\n", 1)
        draw(json.loads(line))
    return True


GLib.io_add_watch(0, GLib.IO_IN | GLib.IO_HUP, incoming)
Gtk.main()
