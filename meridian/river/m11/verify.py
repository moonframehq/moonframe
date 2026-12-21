"""Run the M10 proof and exercise the Moonframe Tasks client across a reboot."""

from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m10"))
import desktop
from desktop import boot


def rows(rgb):
    """The client occupies the right tile. Ignore the entry caret and footer."""
    return b"".join(rgb[y * boot.STRIDE + 664 * 3:y * boot.STRIDE + 1256 * 3]
                    for y in range(166, 322))


def matches_rows(first, second):
    # GTK fades the checkmark for a few frames after a toggle. Ignore small
    # per-channel differences, but require the same labels and check states.
    return sum(abs(a - b) > 24 for a, b in zip(first, second, strict=True)) < 100


def checklist(rgb, done):
    # The fixed 1280 x 720 proof has three 49px rows. Require three inked
    # labels and the correct teal fill in each checkbox before comparing.
    for index, y in enumerate((190, 239, 288)):
        fills = strokes = 0
        for line in range(y - 9, y + 10):
            row = line * boot.STRIDE
            for x in range(680, 699):
                i = row + x * 3
                r, g, b = rgb[i:i + 3]
                fills += r < 55 and 80 < g < 145 and 70 < b < 135
            for x in range(710, 840):
                i = row + x * 3
                strokes += max(rgb[i:i + 3]) < 160
        if strokes < 90 or (fills > 180) != (index == 0 and done):
            return False
    return True


def capture(monitor, folder, name, *, done=False, matches=None):
    end = time.monotonic() + 15
    path = folder / (name + ".ppm")
    while True:
        time.sleep(0.25)
        monitor.execute("screendump", filename=path.name, format="ppm")
        rgb = boot.read_frame(path)
        region = rows(rgb)
        if (desktop.visible(rgb, "desktop")
                and checklist(rgb, done)
                and (matches is None or matches_rows(region, matches))):
            path.with_suffix(".png").write_bytes(boot.png(rgb))
            path.unlink()
            return region
        if time.monotonic() > end:
            raise TimeoutError(f"unexpected Tasks display in {name}")


class TasksProof:
    """Boot Meridian twice and check Tasks, Field Notes and Files."""

    def __call__(self, guest, monitor, folder, restore):
        if not restore:
            guest.key(monitor, "t", "M10 TASKS READY")
            for title in ("check the morning tide", "pack the field recorder", "walk the north trail"):
                for key in title:
                    guest.key(monitor, "spc" if key == " " else key)
                guest.key(monitor, "ret", "M10 TASKS SAVED")
            self.open = capture(monitor, folder, "open")
            guest.key(monitor, "d", "M10 TASKS SAVED", ctrl=True)
            self.done = capture(monitor, folder, "done", done=True)
        else:
            guest.key(monitor, "t", "M10 TASKS RESTORED", "M10 TASKS READY")
            capture(monitor, folder, "tasks", done=True, matches=self.done)
            guest.key(monitor, "d", "M10 TASKS SAVED", ctrl=True)
            capture(monitor, folder, "reopened", matches=self.open)
        guest.key(monitor, "esc", "M10 TASKS CLOSED")


if __name__ == "__main__":
    sys.exit(desktop.main(TasksProof()))
