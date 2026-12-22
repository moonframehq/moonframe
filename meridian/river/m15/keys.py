"""Shared GTK3 desktop shortcuts for Meridian application windows.

Install as /opt/meridian/keys.py alongside apps.py and render.py. Call bind
before connecting the application's own key-press-event handler. GTK keeps
ordinary editing, navigation, and application shortcuts.

Alt+1 and Alt+2 select a desk, Alt+Space focuses the launcher, and Alt+Tab
cycles applications on the current desk. Shift reverses the cycle.

Each shortcut produces one atomic ASCII line on the supervisor's stdout
pipe. The supervisor independently checks the child's liveness, readiness
and focus. Backpressure drops a shortcut rather than replaying stale input.
No worker channel, timer, background thread or pending queue is needed.

The decoder accepts Gdk as an argument so tests need neither GTK nor a
display. Run python3 -B -m unittest -v test_keys from this directory.
"""

import os
import stat


def shortcut(event, gdk):
    """Return a complete supervisor line, or None for ordinary GTK input."""
    masks = gdk.ModifierType
    # Mod2 is Num Lock on the guest keymap. Preserve every other modifier,
    # including Mod5 (AltGr), even if GTK's accelerator mask omits it.
    state = int(event.state) & ~int(masks.LOCK_MASK | masks.MOD2_MASK)
    alt = int(masks.MOD1_MASK)
    shift = int(masks.SHIFT_MASK)
    if state not in (alt, alt | shift):
        return None

    key = event.keyval
    # Some keymaps encode backward Tab in the keysym itself.
    if key == gdk.KEY_ISO_Left_Tab:
        return b"PREV\n"
    if key == gdk.KEY_Tab:
        return b"NEXT\n" if state == alt else b"PREV\n"
    if state == alt:
        if key == gdk.KEY_1:
            return b"DESK 1\n"
        if key == gdk.KEY_2:
            return b"DESK 2\n"
        if key == gdk.KEY_space:
            return b"HOME\n"
    return None


def bind(window, gdk, ready, *, stdout=1):
    """Connect desktop shortcuts to a GTK window using its readiness predicate."""
    # Linux procfs opens a new file description for the supervisor pipe.
    # dup would share O_NONBLOCK with Notes and Files' flushed status lines.
    # Leave standalone terminals and redirected regular files untouched.
    try:
        if not stat.S_ISFIFO(os.fstat(stdout).st_mode):
            return
        fd = os.open(f"/proc/self/fd/{stdout}", os.O_WRONLY | os.O_NONBLOCK)
    except OSError:
        # A missing supervisor must not prevent normal application input.
        return

    def pressed(widget, event):
        line = shortcut(event, gdk)
        if line is None or not ready() or not widget.is_active():
            return False
        try:
            # Each line fits in PIPE_BUF. A nonblocking pipe accepts the
            # whole line or none, even alongside renderer status writes.
            os.write(fd, line)
        except OSError:
            # Full pipe or gone supervisor. Never wait or retry on GTK.
            pass
        return True

    window.connect("key-press-event", pressed)
    window.connect("destroy", lambda _: os.close(fd))
