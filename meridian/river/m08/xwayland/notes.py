"""An X11-only GTK session notebook with a real context menu."""
import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("GdkX11", "3.0")
from gi.repository import Gdk, GdkX11, Gtk

display = Gdk.Display.get_default()
if not isinstance(display, GdkX11.X11Display):
    raise RuntimeError("expected GTK on X11")

window = Gtk.Window(title="Recording notes")
window.set_decorated(False)
window.set_default_size(480, 360)
window.connect("destroy", Gtk.main_quit)
area = Gtk.EventBox()
window.add(area)
panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18, margin=32)
area.add(panel)
heading = Gtk.Label(label="Recording notes   /   X11", xalign=0)
heading.set_name("heading")
panel.pack_start(heading, False, False, 0)
entry = Gtk.Entry(placeholder_text="Take name")
panel.pack_start(entry, False, False, 0)
summary = Gtk.Label(label="Right-click below to mark a take", xalign=0)
panel.pack_start(summary, False, False, 0)

css = Gtk.CssProvider()
css.load_from_data(b"""
    window { background: #207050; }
    label, entry { font: 20px Sans; color: white; }
    #heading { font: bold 24px Sans; }
    entry { background: #194535; padding: 10px; }
    menu, menuitem { background: #ffdf99; }
    menuitem { padding: 10px 18px; }
    menuitem label { color: #3a2815; }
    menuitem:hover { background: #ffc863; }
    menuitem:hover label { color: #834316; }
""")
Gtk.StyleContext.add_provider_for_screen(window.get_screen(), css, 600)

menu = Gtk.Menu()
menu.attach_to_widget(area, None)


def choose(item):
    summary.set_text(item.get_label())
    print("selected", item.get_label(), flush=True)


for text in ("Keep take", "Discard take"):
    item = Gtk.MenuItem(label=text)
    item.connect("select", lambda row: print("hover", row.get_label(), flush=True))
    item.connect("activate", choose)
    menu.append(item)
menu.show_all()


def menu_event(widget, event):
    action = {Gdk.EventType.MOTION_NOTIFY: "motion",
              Gdk.EventType.BUTTON_PRESS: "press",
              Gdk.EventType.BUTTON_RELEASE: "release"}.get(event.type)
    if action:
        print("menu", action, event.x_root, event.y_root, "local", event.x, event.y, flush=True)
    return False


menu.connect("event", menu_event)


def press(widget, event):
    print("press", event.button, flush=True)
    if event.button == 3:
        menu.popup_at_pointer(event)
        return True
    entry.grab_focus()
    print("focus", entry.has_focus(), flush=True)
    return False


def submit(widget):
    print("input", widget.get_text(), flush=True)


def key(widget, event):
    print("key", event.hardware_keycode, Gdk.keyval_name(event.keyval), flush=True)
    return False


entry.connect("notify::has-focus", lambda widget, _: print("focus", widget.has_focus(), flush=True))
entry.connect("key-press-event", key)
area.connect("button-press-event", press)
entry.connect("activate", submit)
window.show_all()
entry.grab_focus()
print("X11 xid", window.get_window().get_xid(), flush=True)
Gtk.main()
