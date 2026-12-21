"""Exercise four Moonframe panels with one GTK renderer across two boots."""

from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m11"))
import verify
from verify import boot, desktop


def result_region(rgb, top):
    # Ignore the launcher, buttons and blinking entry caret. The fixed QEMU
    # display puts the only running app in the right half of the screen.
    return b"".join(rgb[y * boot.STRIDE + 664 * 3:y * boot.STRIDE + 1256 * 3]
                    for y in range(top, top + 60))


def capture(monitor, folder, name, top, before=None, reference=None):
    path = folder / (name + ".ppm")
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        time.sleep(0.25)
        monitor.execute("screendump", filename=path.name, format="ppm")
        rgb = boot.read_frame(path)
        area = result_region(rgb, top)
        if (not desktop.visible(rgb, "desktop") or area.count(bytes.fromhex("fffefa")) < 20000
                or sum(b < 120 for b in area) < 160):
            continue
        if before is not None and verify.matches_rows(area, before):
            continue
        if reference is not None and not verify.matches_rows(area, reference):
            continue
        path.with_suffix(".png").write_bytes(boot.png(rgb))
        path.unlink()
        return area
    raise TimeoutError(f"unexpected renderer output in {name}")


def click(guest, monitor, x, y, *markers):
    guest.poll("before pointer input")
    guest.expected = list(markers)
    monitor.execute("input-send-event", events=[
        {"type": "abs", "data": {"axis": axis, "value": int(v * 32767 / size)}}
        for axis, v, size in (("x", x, 1280), ("y", y, 720))
    ])
    time.sleep(0.15)
    for down in (True, False):
        monitor.execute("input-send-event", events=[
            {"type": "btn", "data": {"down": down, "button": "left"}}
        ])
        time.sleep(0.12)
    guest.wait()


def together(guest, monitor, folder, converted):
    # The restored checklist is already on disk. Reopen it beside both
    # panels and check that neither renderer needs to restart after a resize.
    time.sleep(0.5)
    click(guest, monitor, 385, 488, "M10 CONVERT READY")
    for key in "12":
        guest.key(monitor, key, "M10 CONVERT UPDATED")
    capture(monitor, folder, "again", 278, reference=converted)
    click(guest, monitor, 160, 551, "M10 TALLY RESTORED", "M10 TALLY READY")
    time.sleep(0.5)
    click(guest, monitor, 1066, 346, "M10 TALLY SAVED")  # step 5
    for _ in range(2):
        click(guest, monitor, 949, 257, "M10 TALLY SAVED")  # add
    click(guest, monitor, 160, 425, "M10 TASKS RESTORED", "M10 TASKS READY")
    path = folder / "all.ppm"
    deadline = time.monotonic() + 15
    while True:
        time.sleep(0.3)
        monitor.execute("screendump", filename=path.name, format="ppm")
        rgb = boot.read_frame(path)
        # At 320px per tile, check inside both white result cards and
        # both teal primary buttons. The third client has a white checkbox row.
        samples = ((575, 300), (906, 155), (390, 395), (690, 242), (1220, 259))
        offsets = (y * boot.STRIDE + x * 3 for x, y in samples)
        colors = [rgb[i:i + 3].hex() for i in offsets]
        if colors == ["fffefa", "fffefa", "126c63", "126c63", "fffefa"]:
            break
        if time.monotonic() > deadline:
            raise TimeoutError(f"unexpected tiled desktop colors {colors}")
    path.with_suffix(".png").write_bytes(boot.png(rgb))
    path.unlink()
    # Toggle the first checkbox by pointer, then restore it with Ctrl+D.
    click(guest, monitor, 1000, 260, "M10 TASKS SAVED")
    guest.key(monitor, "d", "M10 TASKS SAVED", ctrl=True)
    click(guest, monitor, 120, 299)  # cannot launch a fourth client
    guest.key(monitor, "q")         # cannot shut down with open apps
    for x, name in ((1100, "TASKS"), (890, "TALLY")):
        click(guest, monitor, x, 460)
        guest.key(monitor, "esc", f"M10 {name} CLOSED")
        time.sleep(0.3)
    click(guest, monitor, 820, 420, "M10 CONVERT UPDATED")  # reverse
    capture(monitor, folder, "reverse", 278, before=converted)
    guest.key(monitor, "esc", "M10 CONVERT CLOSED")


class Panels(verify.TasksProof):
    """Exercise Notes, Files, Tasks, Split, Convert and Tally in one desktop image."""

    profile = "M14"

    def __init__(self):
        self.frames = {}

    def __call__(self, guest, monitor, folder, restore):
        super().__call__(guest, monitor, folder, restore)
        for app, shortcut, keys, top in (("split", "s", ("1", "2"), 288),
                                         ("convert", "c", ("1", "2"), 278),
                                         ("tally", "a", ("spc",), 124)):
            prefix = "M10 " + app.upper()
            durable = app == "tally"
            markers = [prefix + " RESTORED"] if durable and restore else []
            guest.key(monitor, shortcut, *markers, prefix + " READY")
            initial = app + "-initial"
            # Tally must restore the previous final value. Convert starts empty.
            previous = self.frames.get(app if durable else initial)
            self.frames[initial] = capture(monitor, folder, initial, top, reference=previous)
            for key in keys:
                guest.key(monitor, key, prefix + (" SAVED" if durable else " UPDATED"))
            self.frames[app] = capture(monitor, folder, app, top, before=self.frames[initial],
                                       reference=None if durable else self.frames.get(app))
            if app == "split" and restore:
                # Exercise a remainder and a pointer change to the party size.
                for key in ("dot", "0", "1"):
                    guest.key(monitor, key, prefix + " UPDATED")
                odd = capture(monitor, folder, "uneven", top, before=self.frames[app])
                click(guest, monitor, 1110, 245, prefix + " UPDATED")
                capture(monitor, folder, "three", top, before=odd)
            guest.key(monitor, "esc", prefix + " CLOSED")
        if restore:
            together(guest, monitor, folder, self.frames["convert"])


if __name__ == "__main__":
    sys.exit(desktop.main(Panels()))
