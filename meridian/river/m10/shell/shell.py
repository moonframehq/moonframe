"""Meridian desktop. The session owns the apps and reports their state."""

from dataclasses import dataclass
import json
import math
import os
import socket
import sys

from registry import APPS as CATALOG


# Visual order is also tab order.
APPS = {item["id"]: item for item in CATALOG}
MAX_APPS = 3
FULL_HINT = "Close an app with Esc to open another."
SHORTCUTS = {item["key"].lower(): app for app, item in APPS.items()}
SHORTCUTS["q"] = "shutdown"
LIMIT = 1024
ROW_HEIGHT = 62
VISIBLE_ROWS = 6


@dataclass(frozen=True)
class State:
    running: frozenset[str]
    notice: str

    @classmethod
    def receive(cls, channel):
        # One byte beyond the largest legal packet catches truncated records.
        packet = channel.recv(LIMIT)
        if not packet:
            raise ConnectionError("session closed")
        if len(packet) >= LIMIT:
            raise ValueError("oversize state")
        data = json.loads(packet.decode("utf-8"))
        if not isinstance(data, dict) or data.keys() != {"running", "notice"}:
            raise ValueError("invalid state")
        apps, notice = data["running"], data["notice"]
        if (not isinstance(apps, list)
                or len(apps) > MAX_APPS
                or not all(isinstance(app, str) and app in APPS for app in apps)
                or len(set(apps)) != len(apps)
                or not isinstance(notice, str) or "\0" in notice):
            raise ValueError("invalid state fields")
        notice.encode("utf-8")  # Reject escaped lone surrogates before GTK.
        return cls(frozenset(apps), notice)

    @property
    def full(self):
        return len(self.running) >= MAX_APPS

    def allows(self, target):
        if target == "shutdown":
            return not self.running
        return not self.full and target in APPS and target not in self.running

    def indicator(self, app):
        if app in self.running:
            return "running"
        return "full" if self.full else "available"


class Session:
    def __init__(self, channel):
        self.channel = channel
        self.state = None
        self.pending = None

    def refresh(self):
        self.state = State.receive(self.channel)
        self.pending = None

    def request(self, target):
        # Block Q even in the gap between a launch and its first state update.
        if self.pending or not self.state or not self.state.allows(target):
            return
        action = ({"action": "shutdown"} if target == "shutdown"
                  else {"action": "launch", "app": target})
        packet = json.dumps(action, separators=(",", ":")).encode()
        if self.channel.send(packet) != len(packet):
            raise ConnectionError("incomplete request")
        self.pending = target


PAPER = "#f7f5ef"
INK = "#192e39"
TEAL = "#126c63"
AMBER = "#edab49"


def color(cr, hex_color):
    cr.set_source_rgb(*(v / 255 for v in bytes.fromhex(hex_color[1:])))


def polygon(cr, fill, *points):
    color(cr, fill)
    cr.move_to(*points[0])
    for point in points[1:]:
        cr.line_to(*point)
    cr.close_path()
    cr.fill()


def line(cr, ink, weight, *points):
    color(cr, ink)
    cr.set_line_width(weight)
    cr.move_to(*points[0])
    for point in points[1:]:
        cr.line_to(*point)
    cr.stroke()


def disc(cr, fill, x, y, radius):
    color(cr, fill)
    cr.arc(x, y, radius, 0, math.tau)
    cr.fill()


def rounded(cr, fill, x, y, width, height, radius):
    color(cr, fill)
    for i, (cx, cy) in enumerate((
        (x + width - radius, y + radius), (x + width - radius, y + height - radius),
        (x + radius, y + height - radius), (x + radius, y + radius),
    )):
        cr.arc(cx, cy, radius, (i - 1) * math.pi / 2, i * math.pi / 2)
    cr.close_path()
    cr.fill()


def fir(cr, ink, x, y, height):
    cr.save()
    cr.translate(x, y)
    cr.scale(height, height)
    polygon(cr, ink, (-.018, 0), (-.018, -.11), (-.21, -.08),
            (-.09, -.35), (-.16, -.33), (-.055, -.58), (-.11, -.55),
            (0, -1), (.105, -.56), (.06, -.58), (.155, -.32), (.09, -.35),
            (.20, -.09), (.018, -.11), (.018, 0))
    cr.restore()


def landscape(cr, w):
    """A high lake at daybreak. Shorelines stretch, the sun and trees don't."""
    color(cr, "#e1ece6")
    cr.paint()
    sun = w * .695
    disc(cr, AMBER, sun, 105, 43)
    for x, y, length in ((.32, 114, 61), (.37, 108, 22), (.77, 79, 79),
                         (.79, 73, 31), (.60, 124, 55), (.08, 131, 80)):
        rounded(cr, "#faf6e7", w * x, y, length, 4, 2)

    # Swifts over the pass.
    for x, y, size in ((.51, 74, 8), (.54, 59, 6), (.55, 81, 5)):
        x *= w
        color(cr, INK)
        cr.move_to(x - size, y - 4)
        cr.curve_to(x - 3, y - 4, x - 2, y - 2, x, y)
        cr.curve_to(x + 2, y - 4, x + 4, y - 5, x + size, y - 5)
        cr.line_to(x, y + 2)
        cr.fill()

    def ridge(fill, *points):
        polygon(cr, fill, (0, 212), *((w * x, y) for x, y in points), (w, 212))

    ridge("#b3cfca", (0, 113), (.17, 177), (.33, 135), (.39, 156),
          (.51, 120), (.58, 150), (.62, 145), (.7, 175), (.84, 114),
          (.87, 127), (.96, 77), (1, 95))
    ridge("#74a7a5", (0, 165), (.18, 188), (.30, 146), (.33, 150),
          (.46, 91), (.49, 106), (.51, 109), (.59, 155), (.74, 201),
          (.85, 173), (1, 115))
    polygon(cr, "#548e91", (.46*w, 91), (.43*w, 142), (.45*w, 135),
            (.41*w, 181), (.59*w, 155), (.51*w, 109), (.49*w, 106))
    polygon(cr, "#fff9e8", (.36*w, 137), (.46*w, 91), (.49*w, 106),
            (.51*w, 109), (.55*w, 132), (.49*w, 118), (.48*w, 124),
            (.46*w, 110), (.43*w, 131), (.425*w, 121), (.40*w, 135), (.40*w, 128))
    ridge("#397879", (0, 106), (.09, 136), (.16, 143), (.32, 181),
          (.42, 154), (.47, 168), (.50, 167), (.65, 204), (.73, 197),
          (.79, 174), (.88, 161), (1, 100))

    color(cr, "#91c6be")
    cr.rectangle(0, 204, w, 96)
    cr.fill()
    for y, shift, length in ((205, 0, 60), (210, -6, 38), (216, 3, 53),
                             (224, -7, 24), (231, 1, 34), (241, -6, 14)):
        rounded(cr, "#ffdc96", sun + shift - length / 2, y, length, 3, 1.5)
    for x, y, length in ((.42, 218, .13), (.31, 225, .09), (.54, 245, .09),
                         (.24, 257, .14), (.45, 264, .12), (.49, 271, .05)):
        rounded(cr, "#cae0cc", w * x, y, w * length, 2, 1)

    # Far bank and a boathouse with a vermilion roof.
    pine = "#1b5959"
    polygon(cr, pine, (0, 145), (.22*w, 182), (.39*w, 202), (.51*w, 211), (0, 211))
    for i in range(int(.39*w / 5)):
        x = i * 5
        fir(cr, pine, x, 150 + 57*x/(.39*w), 12 + i*19 % 26)
    polygon(cr, pine, (.74*w, 228), (.81*w, 211), (.9*w, 191), (w, 161), (w, 228))
    for i in range(int(.16*w / 6)):
        fir(cr, pine, w - i*6, 173 + 230*i*6/w, 21 + i*23 % 46)
    cr.save()
    cr.translate(.83*w, 212)
    line(cr, INK, 3, (-29, 1), (24, 1))
    line(cr, INK, 3, (-25, 1), (-25, 12))
    line(cr, INK, 3, (-9, 1), (-9, 10))
    polygon(cr, "#ffebbd", (-22, 0), (-22, -15), (-12, -27), (-2, -15), (-2, 0))
    polygon(cr, "#b8663d", (-2, 0), (-2, -16), (21, -16), (21, 0))
    polygon(cr, "#e06c40", (-12, -29), (12, -29), (25, -14), (-1, -14))
    line(cr, INK, 2.5, (-25, -13), (-12, -29), (0, -13), (25, -13))
    rounded(cr, INK, -15, -11, 6, 11, 1)
    rounded(cr, "#ffda7d", 5, -10, 8, 6, 1)
    cr.restore()

    dark = "#143e43"
    polygon(cr, dark, (0, 221), (.11*w, 236), (.2*w, 267), (.32*w, 278),
            (.49*w, 300), (0, 300))
    polygon(cr, dark, (.51*w, 300), (.71*w, 270), (.84*w, 265), (w, 228), (w, 300))
    for x, y, height in ((.01, 257, 123), (.045, 258, 81), (.085, 265, 104),
                         (.12, 272, 78), (.15, 270, 43), (.18, 276, 57),
                         (.23, 281, 28), (.28, 292, 39), (.78, 281, 36),
                         (.87, 275, 49), (.91, 266, 76), (.95, 258, 59), (.99, 260, 106)):
        fir(cr, dark, x*w, y, height)


def draw_icon(area, cr, name):
    if name == "notes":
        # Clothbound journal, paper edge, bookmark and pencil.
        rounded(cr, INK, 6, 5, 39, 47, 5)
        rounded(cr, "#fff7dc", 8, 8, 36, 42, 4)
        rounded(cr, TEAL, 6, 3, 38, 44, 5)
        line(cr, "#65b4a2", 2, (13, 4), (13, 46))
        rounded(cr, "#fff7dc", 19, 13, 18, 11, 1)
        line(cr, TEAL, 1.5, (22, 17), (34, 17))
        line(cr, TEAL, 1.5, (22, 20), (29, 20))
        polygon(cr, "#da6439", (19, 47), (25, 47), (25, 55), (22, 53), (19, 55))
        cr.translate(50, 14)
        cr.rotate(.52)
        rounded(cr, AMBER, -3, 0, 7, 32, 1)
        line(cr, "#cb7634", 2, (3, 5), (3, 32))
        line(cr, INK, 2, (-3, 5), (4, 5))
        polygon(cr, "#f7ce8a", (-3, 32), (4, 32), (.5, 40))
        polygon(cr, INK, (-1, 36), (2, 36), (.5, 40))
    elif name == "files":
        # Manila folder with a folded document peeking out.
        rounded(cr, "#b76830", 3, 9, 22, 21, 4)
        rounded(cr, "#d98936", 3, 14, 49, 35, 4)
        cr.save()
        cr.translate(9, 12)
        cr.rotate(-.12)
        polygon(cr, "#fffbed", (0, 0), (26, 0), (33, 7), (33, 28), (0, 28))
        polygon(cr, "#aac5bb", (26, 0), (26, 7), (33, 7))
        line(cr, TEAL, 2, (5, 7), (19, 7))
        line(cr, TEAL, 2, (5, 12), (24, 12))
        cr.restore()
        polygon(cr, "#ffcd70", (3, 24), (20, 24), (25, 20), (54, 20),
                (51, 46), (5, 46))
        rounded(cr, AMBER, 3, 26, 51, 23, 4)
        rounded(cr, "#fff4ce", 10, 33, 14, 4, 2)
    elif name == "tasks":
        # Enamel clipboard, brass clip and a partially checked list.
        rounded(cr, INK, 7, 6, 42, 48, 6)
        rounded(cr, "#397879", 7, 5, 42, 47, 6)
        rounded(cr, "#fff7dc", 11, 9, 34, 39, 2)
        disc(cr, AMBER, 28, 6, 5)
        disc(cr, INK, 28, 5, 2)
        rounded(cr, "#b76830", 18, 7, 20, 7, 2)
        rounded(cr, AMBER, 18, 6, 20, 6, 2)
        for y, length in ((20, 16), (30, 12), (40, 15)):
            rounded(cr, INK, 26, y - 1, length, 2, 1)
            if y == 40:
                rounded(cr, "#b8663d", 15, y - 4, 8, 8, 2)
                rounded(cr, "#fff7dc", 16.5, y - 2.5, 5, 5, 1)
            else:
                line(cr, TEAL, 2.5, (15, y), (18, y + 3), (23, y - 3))
    elif name == "convert":
        # Opposing arrows on a brass and enamel measuring rule.
        rounded(cr, INK, 4, 7, 48, 44, 7)
        rounded(cr, TEAL, 4, 5, 48, 44, 7)
        rounded(cr, AMBER, 4, 5, 48, 13, 6)
        polygon(cr, AMBER, (4, 12), (52, 12), (52, 18), (4, 18))
        for i in range(9):
            x = 12 + i * 4
            line(cr, INK, 1.6, (x, 18), (x, 10 if i % 2 == 0 else 14))
        line(cr, "#fff7dc", 3, (13, 27), (41, 27))
        line(cr, "#fff7dc", 3, (35, 21), (42, 27), (35, 33))
        line(cr, "#ffcd70", 3, (43, 39), (15, 39))
        line(cr, "#ffcd70", 3, (21, 33), (14, 39), (21, 45))
    elif name == "tally":
        # A pocket abacus with three rows of sliding beads.
        rounded(cr, INK, 3, 6, 50, 46, 7)
        rounded(cr, "#b8663d", 3, 4, 50, 46, 7)
        rounded(cr, "#fff7dc", 8, 9, 40, 36, 3)
        for y, split, fill in ((16, 3, TEAL), (27, 1, AMBER), (38, 2, "#da6439")):
            line(cr, INK, 2, (8, y), (48, y))
            for i in range(4):
                x = 13 + i * 7 + (9 if i >= split else 0)
                rounded(cr, fill, x - 3, y - 4.5, 6, 9, 3)
                disc(cr, "#fff7dc", x - .7, y - 1.8, .9)
    elif name == "split":
        # A scalloped receipt and a brass coin stamped with a division sign.
        rounded(cr, INK, 4, 5, 37, 44, 4)
        rounded(cr, TEAL, 4, 3, 37, 44, 4)
        polygon(cr, "#fff7dc", (8, 8), (37, 8), (37, 44), (32, 41),
                (27, 44), (22, 41), (17, 44), (12, 41), (8, 44))
        rounded(cr, "#da6439", 12, 12, 19, 3, 1.5)
        for y, width in ((20, 9), (25, 12), (30, 7)):
            line(cr, INK, 2, (12, y), (12 + width, y))
            line(cr, TEAL, 2, (28, y), (33, y))
        disc(cr, "#b76830", 39, 40, 15)
        disc(cr, "#ffdc96", 39, 38, 15)
        disc(cr, AMBER, 39, 38, 12)
        rounded(cr, INK, 31, 36.5, 16, 3, 1.5)
        for y in (32, 44):
            disc(cr, INK, 39, y, 2)
    elif name == "power":
        color(cr, INK)
        cr.set_line_width(2)
        cr.arc(10, 11, 7.5, -1, math.pi + 1)
        cr.stroke()
        line(cr, INK, 2, (10, 1), (10, 10))
    elif name == "arrow":
        line(cr, TEAL, 2, (1, 10), (18, 10))
        line(cr, TEAL, 2, (11, 3), (18, 10), (11, 17))
    elif name == "dot":
        disc(cr, TEAL, 5, 5, 4)


CSS = b"""
window, label, button {
    font-family: "DejaVu Sans";
    font-size: 14px;
    color: #192e39;
    text-shadow: none;
}
window { background: #f7f5ef; }
scrolledwindow, viewport { background: #f7f5ef; border: 0; }
separator { background: #d4dcd5; min-height: 1px; }
button {
    background: transparent;
    border: 0;
    border-radius: 10px;
    padding: 6px 12px;
    box-shadow: none;
    outline: none;
    transition: none;
}
button:hover { background: #e5eee6; }
button:active { background: #d1e6dc; }
button:focus { box-shadow: inset 0 0 0 2px #126c63; }
button:disabled { background: transparent; }
button.power {
    padding: 8px 12px;
    border: 1px solid #b9c7c0;
    border-radius: 8px;
}
button.power:disabled { opacity: .53; }
.heading { font-size: 13px; font-weight: bold; letter-spacing: 2px; color: #126c63; }
.title { font-size: 19px; font-weight: bold; }
.detail { color: #526963; }
.key {
    font-size: 14px;
    font-weight: bold;
    border: 1px solid #a8bcb4;
    border-bottom-width: 2px;
    border-radius: 6px;
    min-width: 27px;
    min-height: 25px;
}
.live { color: #126c63; font-weight: bold; }
button.full { opacity: .65; }
window.compact button.app { padding: 6px 4px; }
window.compact .title { font-size: 17px; }
window.compact .detail, window.compact .live { font-size: 12px; }
"""


def desktop(session):
    # Keep the wire protocol importable on the host without GTK or a display.
    import cairo
    import gi

    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    gi.require_version("PangoCairo", "1.0")
    gi.require_foreign("cairo")
    from gi.repository import Gdk, GLib, Gtk, Pango, PangoCairo

    class Column(Gtk.Box):
        # Let GTK give up the spare width as River adds tiles.
        def do_get_preferred_width(self):
            minimum, _ = Gtk.Box.do_get_preferred_width(self)
            return minimum, max(minimum, 800)

    window = Gtk.Window(title="Meridian")
    window.set_decorated(False)
    window.set_default_size(1280, 720)
    window.connect("delete-event", lambda *_: True)
    window.connect("destroy", lambda *_: Gtk.main_quit())
    css = Gtk.CssProvider()
    css.load_from_data(CSS)
    Gtk.StyleContext.add_provider_for_screen(
        window.get_screen(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    )

    def label(text, style=None, flexible=False):
        item = Gtk.Label(label=text, xalign=.5 if style == "key" else 0,
                         valign=Gtk.Align.CENTER)
        if style:
            item.get_style_context().add_class(style)
        if flexible:
            item.set_ellipsize(Pango.EllipsizeMode.END)
            item.set_single_line_mode(True)
        return item

    def icon(name, size, *, artwork=False):
        area = Gtk.DrawingArea(valign=Gtk.Align.CENTER, halign=Gtk.Align.CENTER)
        area.set_size_request(size, size)

        def draw(widget, cr):
            if artwork:
                cr.scale(size / 56, size / 56)
            draw_icon(widget, cr, name)

        area.connect("draw", draw)
        return area

    def pack(box, child, expand=False):
        box.pack_start(child, expand, True, 0)
        return child

    root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    window.add(root)
    banner = pack(root, Gtk.DrawingArea(), True)
    banner.set_size_request(-1, 100)
    cached = None
    ready = False
    failed = False

    def disconnect():
        nonlocal failed
        failed = True
        window.set_sensitive(False)
        Gtk.main_quit()
        return GLib.SOURCE_REMOVE

    def paint(area, cr):
        nonlocal cached
        w, h = area.get_allocated_width(), area.get_allocated_height()
        scale = area.get_scale_factor()
        key = (w, h, scale)
        if not cached or cached[0] != key:
            surface = cairo.ImageSurface(cairo.FORMAT_RGB24, w * scale, h * scale)
            surface.set_device_scale(scale, scale)
            ctx = cairo.Context(surface)
            ctx.save()
            ctx.scale(h / 300, h / 300)
            landscape(ctx, w * 300 / h)
            ctx.restore()

            # Set the wordmark at output resolution, independently of the art.
            size = min(38, w / 16, h / 6)
            ctx.translate(max(24, (w - 752) / 2), h * .18)
            disc(ctx, TEAL, 0.55*size, 0, .55*size)
            ctx.save()
            ctx.scale(size / 40, size / 40)
            polygon(ctx, PAPER, (22, -18), (26, -4), (40, 0), (26, 4),
                    (22, 18), (18, 4), (4, 0), (18, -4))
            disc(ctx, AMBER, 22, 0, 4)
            ctx.restore()
            title = PangoCairo.create_layout(ctx)
            font = Pango.FontDescription.from_string("DejaVu Sans Bold")
            font.set_absolute_size(size * Pango.SCALE)
            title.set_font_description(font)
            title.set_text("Meridian", -1)
            ink, _ = title.get_pixel_extents()
            color(ctx, INK)
            ctx.move_to(size*1.42, -ink.y - ink.height/2)
            PangoCairo.show_layout(ctx, title)
            cached = key, surface
        cr.set_source_surface(cached[1], 0, 0)
        cr.paint()

    def drawn(widget, cr):
        nonlocal ready
        if not ready and not failed and cached and widget.get_mapped():
            ready = True
            try:
                print("READY", flush=True)
            except OSError:
                disconnect()

    banner.connect("draw", paint)
    window.connect_after("draw", drawn)

    column = pack(root, Column(orientation=Gtk.Orientation.VERTICAL,
                               halign=Gtk.Align.CENTER))
    column.set_margin_start(22)
    column.set_margin_end(22)
    column.set_margin_top(18)
    column.set_margin_bottom(16)
    heading = pack(column, Gtk.Box(spacing=12))
    heading.set_margin_bottom(10)
    pack(heading, label("APPLICATIONS", "heading"), True)
    count = pack(heading, label("", "detail"))
    # Keep the footer outside the viewport. Only the rows scroll as
    # the catalog grows or the available height shrinks.
    scroll = pack(column, Gtk.ScrolledWindow())
    scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
    scroll.set_max_content_height(VISIBLE_ROWS * (ROW_HEIGHT + 1))
    scroll.set_propagate_natural_height(True)
    listing = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    scroll.add(listing)
    listing.set_focus_vadjustment(scroll.get_vadjustment())
    buttons = {}
    indicators = {}
    rows = []

    def activate(target):
        if failed or session.pending:
            return
        try:
            session.request(target)
        except OSError:
            disconnect()
            return
        if session.pending:
            render()

    def button_for(target, parent, name):
        button = pack(parent, Gtk.Button())
        button.get_accessible().set_name(name)
        button.connect("clicked", lambda _: activate(target))
        buttons[target] = button
        return button

    for app, item in APPS.items():
        pack(listing, Gtk.Separator())
        button = button_for(app, listing, item["title"])
        button.set_tooltip_text(item["detail"])
        button.get_style_context().add_class("app")
        button.set_size_request(-1, ROW_HEIGHT)
        row = Gtk.Box(spacing=16)
        rows.append(row)
        button.add(row)
        pack(row, icon(item["icon"], 48, artwork=True))
        copy = pack(row, Gtk.Box(orientation=Gtk.Orientation.VERTICAL,
                                 spacing=3, valign=Gtk.Align.CENTER), True)
        pack(copy, label(item["title"], "title", True))
        pack(copy, label(item["detail"], "detail", True))
        switch = pack(row, Gtk.Stack(valign=Gtk.Align.CENTER))
        available = Gtk.Box(spacing=14)
        pack(available, label(item["key"], "key"))
        pack(available, icon("arrow", 20))
        available.set_halign(Gtk.Align.END)
        switch.add_named(available, "available")
        running = Gtk.Box(spacing=7)
        pack(running, icon("dot", 10))
        pack(running, label("Running", "live"))
        switch.add_named(running, "running")
        switch.add_named(label("At limit", "detail"), "full")
        indicators[app] = switch

    pack(column, Gtk.Separator())
    footer = pack(column, Gtk.Box(spacing=12))
    footer.set_margin_top(12)
    notice = pack(footer, label("", "detail", True), True)
    power = button_for("shutdown", footer, "Power off")
    power.set_halign(Gtk.Align.END)
    power.get_style_context().add_class("power")
    controls = Gtk.Box(spacing=10)
    power.add(controls)
    pack(controls, icon("power", 20))
    pack(controls, label("Power off"))
    pack(controls, label("Q", "key"))

    def resize(widget, allocation):
        # At four tiles (320 px), keep the status and shortcut visible and
        # give the notice its own line above the power control.
        compact = allocation.width < 420
        style = widget.get_style_context()
        if compact == style.has_class("compact"):
            return
        if compact:
            style.add_class("compact")
        else:
            style.remove_class("compact")
        column.set_margin_start(12 if compact else 22)
        column.set_margin_end(12 if compact else 22)
        for row in rows:
            row.set_spacing(8 if compact else 16)
        footer.set_orientation(Gtk.Orientation.VERTICAL if compact else Gtk.Orientation.HORIZONTAL)

    window.connect("size-allocate", resize)

    def render():
        state = session.state
        count.set_text(f"{len(state.running)} running")
        for target, button in buttons.items():
            button.set_sensitive(not session.pending and state.allows(target))
            if target in APPS:
                indicator = state.indicator(target)
                indicators[target].set_visible_child_name(indicator)
                style = button.get_style_context()
                if indicator == "full":
                    style.add_class("full")
                else:
                    style.remove_class("full")
                item = APPS[target]
                status = {"running": "running", "full": FULL_HINT,
                          "available": f"press {item['key']} to open"}[indicator]
                button.get_accessible().set_name(f"{item['title']}, {status}")
        hint = "Esc closes each app." if state.running else ""
        message = FULL_HINT if state.full else " ".join(state.notice.splitlines()) or hint
        notice.set_text(message)
        notice.set_tooltip_text(message or None)
        power.set_tooltip_text(hint or "Power off (Q)")

    def keypress(widget, event):
        modifiers = Gtk.accelerator_get_default_mod_mask() & ~Gdk.ModifierType.SHIFT_MASK
        if event.state & modifiers:
            return False
        key = Gdk.keyval_name(Gdk.keyval_to_lower(event.keyval))
        if key not in SHORTCUTS:
            return False
        activate(SHORTCUTS[key])
        return True

    def changed(source, condition):
        if condition & errors:
            return disconnect()
        try:
            session.refresh()
        except (OSError, ValueError, RecursionError):
            return disconnect()
        if not window.get_visible():
            window.show_all()
        render()
        return GLib.SOURCE_CONTINUE

    window.connect("key-press-event", keypress)
    errors = GLib.IO_HUP | GLib.IO_ERR | GLib.IO_NVAL
    GLib.io_add_watch(session.channel.fileno(), GLib.PRIORITY_DEFAULT,
                      GLib.IO_IN | errors, changed)
    Gtk.main()
    return int(failed)


def main():
    os.environ["GDK_BACKEND"] = "wayland"
    try:
        fd = int(os.environ.pop("MERIDIAN_FD"))
        if fd < 3:
            raise ValueError("invalid descriptor")
        with socket.socket(fileno=fd) as channel:
            if channel.family != socket.AF_UNIX or channel.type != socket.SOCK_SEQPACKET:
                raise ValueError("invalid socket")
            channel.getpeername()
            channel.set_inheritable(False)
            channel.setblocking(False)
            return desktop(Session(channel))
    except (KeyError, OSError, ValueError):
        print("Meridian session unavailable", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
