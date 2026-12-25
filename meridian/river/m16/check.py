"""Use the desktop with a real mouse and keyboard, and check what it shows."""

import argparse
from pathlib import Path
import re
import sys
import time

import looks

# Stacking and tearing paint two whole frames in one step. Moving paints none.
LATE = 2
# The focused tab, just below its title.
BRASS = (0xF8, 0xC5, 0x46)


def color(rgb, x, y):
    at = y * looks.boot.STRIDE + x * 3
    return tuple(rgb[at:at + 3])


def near(got, want, slack=14):
    return all(abs(a - b) <= slack for a, b in zip(got, want))


class Check:
    def __init__(self, guest, out):
        self.guest, self.out = guest, out

    def shows(self, name, test, seconds=5):
        """Wait until the screen passes a test. Keep its last picture."""
        end = time.monotonic() + seconds
        while True:
            rgb = self.guest.picture(self.out / f"{name}.png")
            if test(rgb):
                print(f"ok {name}", flush=True)
                return
            if time.monotonic() > end:
                raise RuntimeError(f"{name}: the screen is not as expected, see {name}.png")
            time.sleep(0.1)

    def run(self):
        guest = self.guest
        for app in ("terminal", "notes"):
            guest.seen = 0
            guest.wait(f"map meridian.{app}")
        # Either app can come first. Raise the one this check starts with.
        time.sleep(0.5)
        guest.click(200, 125)
        self.shows("raise", lambda p: near(color(p, 150, 132), BRASS))

        # Drop the terminal on the notes' tab: two tabs in one frame.
        guest.drag((200, 125), (640, 205))
        guest.wait("dragged")
        self.shows("stack", lambda p: near(color(p, 780, 212), BRASS)
                   and not near(color(p, 685, 212), BRASS))
        guest.click(600, 203)
        self.shows("tab", lambda p: near(color(p, 685, 212), BRASS)
                   and not near(color(p, 780, 212), BRASS))
        guest.drag((750, 205), (300, 320))
        guest.wait("dragged")
        self.shows("tear", lambda p: near(color(p, 350, 326), BRASS)
                   and not near(color(p, 780, 212), BRASS))

        def brick(p):
            r, g, b = color(p, 900, 200)
            return r > 1.5 * g and r > 1.5 * b

        guest.drag((640, 15), (640, 330))
        offset = int(guest.wait(r"pull offset=(\d+)")[1])
        if not 300 <= offset <= 330:
            raise RuntimeError(f"the screen stopped at {offset}")
        self.shows("pull", brick)
        guest.drag((640, 330), (640, 5))
        guest.wait("pull offset=0")
        self.shows("back", lambda p: not brick(p))
        guest.key("alt", "2")
        self.shows("studio", brick)
        guest.key("alt", "1")
        self.shows("desk", lambda p: not brick(p))

        # Change the look from the desktop it draws, then break it.
        look = "Looks/low-tide/look.luau"
        guest.click(300, 500)
        guest.type(f"sed -i s/f5b82e/4fb286/ {look}\n")
        guest.wait("look low-tide")

        def green(p):
            r, g, b = color(p, 350, 326)
            return g > r + 20 and g > b + 20

        self.shows("edit", green)
        guest.type(f"echo oops >> {look}\n")
        guest.wait("look low-tide failed")
        self.shows("broken", green)

        guest.click(1259, 50)
        guest.wait("session: stop")
        guest.wait("M09 POWEROFF")
        guest.process.wait(15)
        print("ok quit")

        drags = [tuple(map(int, drag)) for drag in re.findall(
            r"dragged steps=(\d+) press_us=(\d+) worst_us=(\d+) late=(\d+)", guest.text())]
        steps, presses, moves, late = zip(*drags)
        print(f"{sum(steps)} steps in {len(drags)} drags, "
              f"slowest press {max(presses)} us, slowest move {max(moves)} us, {sum(late)} late")
        if sum(late) > LATE:
            raise RuntimeError(f"{sum(late)} moves took longer than a frame at 120 Hz")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("images", type=Path, help="folder made by m09/build.sh --desktop")
    parser.add_argument("out", type=Path, help="new folder for the pictures and logs")
    parser.add_argument("--accel", default="hvf", choices=("hvf", "kvm", "tcg"))
    args = parser.parse_args()
    out = args.out.absolute()
    out.mkdir()
    with looks.machine(args.images.absolute(), out, out / "home", args.accel) as guest:
        Check(guest, out).run()


if __name__ == "__main__":
    sys.exit(main())
