# M15 · Two desks and launcher search

Leave an unfinished task on Desk 1. Press **Alt+2**, then **S** to split
a bill. Press **Alt+1** to return to the task with the draft still in the
entry. Switching desks keeps each process and its Wayland window alive.

![Split and Convert on Desk 2 with Tasks on Desk 1](screenshots/pair.png)

## Controls

- Click a desk or press **Alt+1** or **Alt+2**. Each desk remembers its last
  focused app. Empty desks focus the shared launcher.
- **Alt+Tab** cycles the active desk's apps in catalog order. Add **Shift**
  to reverse. **Alt+Space** focuses the launcher.
- With the launcher focused, press **/** or **Ctrl+K**, or click the search
  field. Search by title, ID or description. **Enter** activates the first
  match. **Esc** clears the query and exits search. While typing, app and
  desk shortcuts are suspended.
- Click a running app or press its letter to return to it, including across
  desks. Each app can run once. Each desk has room for three apps in
  addition to the launcher. Close an app with **Esc** in its window.
  **Q** in the launcher powers off only after both desks are empty.

![Searching for an app on the other desk](screenshots/find.png)

## Run the guest

Use the [M10 prerequisites](../m10/README.md). From the repository root,
build once and give each run a new evidence directory.

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh --desktop "$work/image"
python3 -B meridian/river/m15/demo.py "$work/image" "$work/proof"
python3 -B meridian/river/m15/demo.py "$work/image" "$work/interactive" \
    --interactive --home "$work/home"
```

The default uses Apple Silicon HVF. Add `--accel tcg` to use software
emulation. The automated run uses its own disposable disk. It repeats the
[six-app checks](../m14/README.md) across two boots, then uses real QEMU
pointer and keyboard events. It checks the selected desk on screen, saves a
draft after a round trip, tests a blocked shutdown and requires updates
from the right clients after cycling and searching. Inspect the PNGs and
serial logs in `proof/second`.

## Scope and measurement

The [supervisor](../m10/session/README.md) owns membership. The
[launcher](../m10/shell/README.md) receives full snapshots and sends
requests. The [window manager](../src/session/desktop.rs) listens on a
private datagram socket only in desktop mode. A view names a focus target
and the windows to hide. Hidden clients stay out of the visible layout
until the next switch. The GTK clients forward shortcuts through their
existing status pipes. The guest uses one output. Windows stay on the desk
where they opened. Membership ends at shutdown. Only the existing app
save formats persist across boots.

To compare snapshot handling, save the M14 shell as a Python file and run
the following from the repository root. The benchmark alternates eleven
rounds of 10,000 updates per version, using two running apps and all six
rows. It measures decoding and row decisions, excluding I/O and GTK drawing.

```sh
git show a0abe8624:meridian/river/m10/shell/shell.py > "$work/before.py"
python3 -B meridian/river/m15/bench.py "$work/before.py"
```
