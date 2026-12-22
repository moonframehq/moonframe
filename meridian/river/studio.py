"""Embedded GTK receiver for the opt-in session. FD 0 is a private socketpair."""
import io
import os
import socket
import sys
import wave


def receive(replacement):
    channel = socket.socket(fileno=0)
    channel.sendall(b"R")
    if not replacement:
        with channel.makefile("rb") as stream:
            clip = stream.read(46)
        with wave.open(io.BytesIO(clip)) as wav:
            if wav.getparams()[:4] != (1, 1, 8000, 2) or wav.readframes(2) != b"\x7f\x81":
                raise ValueError("wrong selection")
        channel.sendall(b"Y")
    return channel


def run():
    import gi

    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import GLib

    GLib.set_prgname("studio")
    from gi.repository import Gdk, Gtk

    replacement = sys.argv[1] == "replacement"
    channel = receive(replacement)
    if replacement:
        title = "Studio   /   Restarted"
        detail = "Waiting for permission"
        color = "#694388"
    else:
        title = "Studio   /   Nightfall"
        detail = "Preview received   ·   8 kHz mono"
        color = "#207050"

    def disconnect(*_):
        # No more input is permitted, including replay after a restart.
        if channel.recv(1):
            os._exit(2)
        Gtk.main_quit()
        return False

    def key(widget, event):
        if event.keyval == Gdk.KEY_q:
            widget.destroy()

    window = Gtk.Window()
    window.set_decorated(False)
    window.set_default_size(640, 720)
    window.connect("destroy", Gtk.main_quit)
    window.connect("key-press-event", key)
    label = Gtk.Label()
    label.set_markup(f"<b>{title}</b>\n\n{detail}")
    label.set_halign(Gtk.Align.START)
    label.set_valign(Gtk.Align.START)
    label.set_margin_start(42)
    label.set_margin_top(46)
    window.add(label)
    css = Gtk.CssProvider()
    css.load_from_data(f"window {{background: {color};}} label {{color: white; font: 22px Sans;}}".encode())
    Gtk.StyleContext.add_provider_for_screen(window.get_screen(), css, 600)
    GLib.io_add_watch(0, GLib.IO_IN | GLib.IO_HUP | GLib.IO_ERR, disconnect)
    window.show_all()
    Gtk.main()


if __name__ == "__main__":
    run()
