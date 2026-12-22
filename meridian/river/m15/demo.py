"""Check workspace switching and search after the two-boot panel regression."""

from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m12"))
import demo
from demo import boot, desktop


def switch(guest, monitor, *keys):
    guest.poll("before switching")
    chord = ("alt", *keys)
    monitor.execute("input-send-event", events=[
        {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": key}}}
        for down in (True, False) for key in (chord if down else reversed(chord))
    ])
    # Switching has no serial marker. Give the compositor a frame to send
    # the focus transition. The next app-specific marker verifies delivery.
    time.sleep(0.6)
    guest.poll("switching")


def empty_desk(monitor, folder, desk):
    # In the full-width launcher the left edge of each desk button is
    # teal when selected, with a darker shade under the pointer.
    path = folder / "desk.ppm"
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        time.sleep(0.2)
        monitor.execute("screendump", filename=path.name, format="ppm")
        rgb = boot.read_frame(path)
        offsets = [190 * boot.STRIDE + x * 3 for x in (270, 670)]
        colors = [rgb[i:i + 3].hex() for i in offsets]
        if (colors[desk - 1] in ("126c63", "105e57")
                and colors[2 - desk] in ("e7ede6", "d8e6dc")):
            path.unlink()
            return
    raise TimeoutError(f"missing full-width launcher on Desk {desk}")


def focused(monitor, folder, app, width=640):
    # READY is emitted by the app. Its panel and the launcher's focus
    # snapshot may still be waiting for a frame on software emulation.
    center = {"files": 362, "tasks": 425, "convert": 488, "split": 614}[app]
    path = folder / "focus.ppm"
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        time.sleep(0.2)
        monitor.execute("screendump", filename=path.name, format="ppm")
        rgb = boot.read_frame(path)
        # Only the Current badge has an amber fill in the indicator column.
        counts = []
        for y in range(center - 12, center + 13):
            start = y * boot.STRIDE + (width - 135) * 3
            counts.append(rgb[start:start + 115 * 3].count(bytes.fromhex("ffdc96")))
        if sum(counts) > 900:
            path.unlink()
            return
    raise TimeoutError(f"waiting for {app} focus")


class Desks(demo.Panels):
    """Verify the launcher, six bundled apps and both desks in a disposable guest."""

    profile = "M15"

    def __call__(self, guest, monitor, folder, restore):
        super().__call__(guest, monitor, folder, restore)
        if not restore:
            return

        # Test native-client shortcuts and pointer return to a running row.
        guest.key(monitor, "f", "M10 FILES RESTORED", "M10 FILES READY")
        switch(guest, monitor, "2")
        empty_desk(monitor, folder, 2)
        demo.click(guest, monitor, 380, 360)
        focused(monitor, folder, "files")
        guest.key(monitor, "esc", "M10 FILES CLOSED")
        # Choose an empty desk by pointer, then return to Desk 1.
        demo.click(guest, monitor, 820, 190)
        empty_desk(monitor, folder, 2)
        demo.click(guest, monitor, 420, 190)
        empty_desk(monitor, folder, 1)
        guest.key(monitor, "k", ctrl=True)
        for key in "task":
            guest.key(monitor, key)
        desktop.capture(monitor, folder, "search", view="desktop")
        guest.key(monitor, "ret", "M10 TASKS RESTORED", "M10 TASKS READY")
        for key in "bring the spare battery":
            guest.key(monitor, "spc" if key == " " else key)
        switch(guest, monitor, "2")
        empty_desk(monitor, folder, 2)
        guest.key(monitor, "q")  # Desk 1 still owns an unsaved draft.
        guest.key(monitor, "s", "M10 SPLIT READY")
        for key in "12":
            guest.key(monitor, key, "M10 SPLIT UPDATED")
        demo.capture(monitor, folder, "other", 288, reference=self.frames["split"])

        switch(guest, monitor, "spc")
        guest.key(monitor, "c", "M10 CONVERT READY")
        focused(monitor, folder, "convert", 426)
        switch(guest, monitor, "tab")
        focused(monitor, folder, "split", 426)
        guest.key(monitor, "0", "M10 SPLIT UPDATED")
        switch(guest, monitor, "shift", "tab")
        focused(monitor, folder, "convert", 426)
        guest.key(monitor, "8", "M10 CONVERT UPDATED")
        desktop.capture(monitor, folder, "pair", view="desktop")
        switch(guest, monitor, "1")
        focused(monitor, folder, "tasks")
        desktop.capture(monitor, folder, "draft", view="desktop")
        # A blank entry cannot produce SAVED. The original client must
        # survive, have the draft and regain keyboard focus.
        guest.key(monitor, "ret", "M10 TASKS SAVED")
        switch(guest, monitor, "spc")
        guest.key(monitor, "slash")
        for key in "split":
            guest.key(monitor, key)
        desktop.capture(monitor, folder, "find", view="desktop")
        guest.key(monitor, "ret")
        focused(monitor, folder, "split", 426)
        guest.key(monitor, "1", "M10 SPLIT UPDATED")
        guest.key(monitor, "esc", "M10 SPLIT CLOSED")
        switch(guest, monitor, "tab")
        focused(monitor, folder, "convert")
        guest.key(monitor, "esc", "M10 CONVERT CLOSED")
        switch(guest, monitor, "1")
        focused(monitor, folder, "tasks")
        guest.key(monitor, "esc", "M10 TASKS CLOSED")


if __name__ == "__main__":
    sys.exit(desktop.main(Desks()))
