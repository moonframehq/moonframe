"""Native GTK3 test client. Each instance connects to River independently."""
import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk

source = sys.argv[1] == "Studio"
window = Gtk.Window()
window.set_decorated(False)
window.set_default_size(640, 360)
window.connect("destroy", Gtk.main_quit)
area = Gtk.EventBox()
window.add(area)
label = Gtk.Label()
label.set_name("caption")
area.add(label)
css = Gtk.CssProvider()
color = "#207050" if source else "#204080"
css.load_from_data(("window {background: " + color + ";} "
                    "#caption {color: white; font: 22px Sans;}").encode())
Gtk.StyleContext.add_provider_for_screen(window.get_screen(), css, 600)
label.set_halign(Gtk.Align.START)
label.set_valign(Gtk.Align.START)
label.set_margin_start(42)
label.set_margin_top(40)
label.set_text("Studio   /   Drag recording title" if source else "Artwork   /   Drop title here")
targets = [Gtk.TargetEntry.new("text/plain", 0, 0)]


def provide(widget, context, data, info, time):
    data.set(data.get_target(), 8, b"Nightfall")


def receive(widget, context, x, y, data, info, time):
    title = data.get_data().decode("ascii")
    print(f"drop {title} at {x},{y}", flush=True)
    label.set_text(f"Artwork   /   Received {title}")
    Gtk.drag_finish(context, True, False, time)


def click(widget, event):
    if event.button == 3:
        menu = Gtk.Menu()
        menu.attach_to_widget(widget, None)
        for name in ["Recording", "Properties", "Dismiss"]:
            item = Gtk.MenuItem(label=name)
            item.connect("activate", lambda _, title=name: print("selected", title, flush=True))
            menu.append(item)
        menu.show_all()
        menu.popup_at_pointer(event)
        return True
    return False


def key(widget, event):
    if event.keyval == Gdk.KEY_q:
        window.destroy()
    if event.keyval == Gdk.KEY_f:
        window.fullscreen()


if source:
    area.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, targets, Gdk.DragAction.COPY)
    area.connect("drag-data-get", provide)
else:
    area.drag_dest_set(Gtk.DestDefaults.ALL, targets, Gdk.DragAction.COPY)
    area.connect("drag-data-received", receive)
area.connect("button-press-event", click)
window.connect("key-press-event", key)
window.show_all()
Gtk.main()
