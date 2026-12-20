# M08 · XWayland alongside foot

From the checkout root, with Docker running and a destination that does not exist, run

```sh
sh meridian/river/m08/xwayland/run.sh /tmp/meridian-x11-01
```

The runner uses the pinned Alpine image from the River smoke test, Alpine edge
packages and locked Cargo dependencies. It runs Python unit tests and builds
Meridian and the existing pointer driver with a two-CPU limit and two Cargo jobs.
It disconnects the container from the bridge before starting headless Weston
and nested River. The default [smoke test](../../smoke.py) still disables XWayland.

## What to inspect

- `architecture.txt` and `packages.txt` record the guest architecture and actual
  package revisions. Keep these with `session.log` since edge changes.
- `native.png` shows a single foot. In `mapped.png` and `split.png` the same
  terminal and a GTK 3 recording notebook share 1280 × 720. Check `wm.log`
  for the v6 binding, 640 × 720 proposals, clips and X window dimensions.
  Foot can round its contents to whole cells.
- The pointer clicks (300, 420) and (900, 420) must each produce a new River
  interaction, focus and render. Look for `together` in `foot.input` and
  `input demo` in `notes.log`. GTK requires an X11 display and reports its XID,
  entry focus, hardware codes and keysyms. One virtual Wayland keyboard stays
  attached with a standard US XKB map across both clients. Compare evdev codes
  in `keyboard.log` with the X11 codes (evdev plus eight) in `notes.log`.
- Right-click (860, 320). The driver measures the two rows in `popup.png`,
  enters the menu and moves within the top row. GTK must report hover on
  Keep alone. Check `hover Keep take` and `selected Keep take` in
  `notes.log` and the dismissed menu in `selected.png`. The menu must take
  input without becoming a third tile. The final GTK motion, press and release
  must all match the target in output coordinates. See `session.log` for the
  comparison and `notes.log` for GTK root and local positions.
- SIGKILL targets only the GTK child. Before another click, foot must receive
  `survived` and fill both halves in `restored.png`. The terminal then exits
  on `quit` and the WM completes its stop handshake.

**Popup pointer drift.** On River 0.5.2-r0, wlroots 0.20.2-r1 and Xwayland
24.1.15-r0, moving directly from (860, 320) to (910, 345) highlighted Keep.
GTK then reported the press and release at (960, 370), activating Discard.
That jump matches the preceding delta. The trace does not identify which
component caused it. Repeating the same point did not help. The working
sequence moves to (909, 344), moves to (910, 345), presses and releases
with 60 ms between events. Both motions and both button coordinates are
checked in GTK. To reproduce the direct jump, omit `pointer(*APPROACH)`
in `scenario.py` and inspect the events in `notes.log`. This
workaround only changes test input. The underlying drift remains unresolved.

## Isolation and failures

Run only through Docker. There are no host mounts, devices or forwarded display
variables. The session runs as an unprivileged user. River owns the fresh
container's X0 listener. A wrapper keeps wlroots' fds and adds a fresh local
MIT cookie and disables TCP. Only the notebook gets `DISPLAY=:0`. A second
connection must receive X11 SetupFailed without the cookie. The private home,
authority and sockets stay in the guest. Only evidence is copied out. The
runner removes its container on exit, including on a failed assertion.

If setup fails, check the pinned River 0.5.2-r0 package and registry access.
A missing X0 listener, authorization failure or GTK startup failure points to
`river.log` and `notes.log`. A timeout names the expected event or pixel sample
in `session.log`. Inspect the last capture and compare `wm.log` with `foot.log`
and `notes.log` before retrying with a fresh directory.

This tests a real X11 GTK client and an in-tile menu in Meridian's column
layout. It does not establish isolation between trusted same-user clients,
cross-seam popup clipping, X server restart, clipboard exchange or hardware
presentation. No WM or rendering hot path changes. The waits are test deadlines,
not frame measurements.
