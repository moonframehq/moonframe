# M08 · Private Meridian portals

From the checkout root, with Docker running and a new evidence path, run

```sh
sh meridian/river/m08/portals/run.sh /tmp/meridian-portals-01
```

The runner uses the River smoke image, Alpine edge packages and the locked
Meridian WM build (two jobs). It copies sources without host mounts, detaches
the container from the network after setup and runs as an unprivileged user.
Only run the session through this script. A new home, dconf database, D-Bus
daemon and headless Weston → River display live inside the disposable lab.
A foot tile keeps Meridian running between dialogs. No login services,
hardware, host display or existing settings are required.

## What counts as a pass

The runner includes `python3 -B -m unittest -v test_client` for lifetime and
filtering rules. The integration gate also requires a zero exit and
`PASS Meridian portals` in `session.log`. Keep `packages.txt` with the evidence.

1. Start **xdg-desktop-portal** and **xdg-desktop-portal-gtk** and check
   both bus owners against the launched PIDs. Route only Settings and
   FileChooser to GTK. Read `org.freedesktop.appearance/color-scheme` via
   ReadOne. A separate fixture changes the private GNOME color preference.
   Require SettingChanged and a matching fresh read.
2. Open the real chooser. Require a new Meridian tile and painted pixels,
   click Cancel via the River virtual pointer, and require Response 1 with
   no URIs. Open again,
   call Request.Close once and require dismissal without waiting for a
   Response. Inspect `cancel.png`, `close.png` and `wm.log`.
3. Kill the frontend with another chooser open (`loss.png`). Require
   NameOwnerChanged to clear the pending request and cached setting.
   Stop the lab GTK backend too, since it may retain an orphan dialog.
   Restart both services on the same bus, verify a new owner and reread
   the setting. Replay the first cancellation into the client's matching
   logic while a fresh chooser is open. Only a fresh Cancel click may finish it
   (`recovered.png`). The replay is local, not a forged bus signal.

The client issues bounded synchronous calls on a separate process from the
WM. It subscribes before opening, checks the returned path against a fresh
handle token and addresses the unique owner directly. It never reads a
selected file. No existing rendering, provider or input path changes, so
there are no before/after frame measurements.

## Lab input

The first run with xdg-desktop-portal 1.22.1, GTK backend 1.15.3 and GTK
3.24.52 read scheme 0, received change 1 and read back 1. A one-shot
wtype Escape left the chooser open until timeout cleanup called Close.
The driver now attaches the keyboard and pointer before GTK starts and
targets the visible Cancel button at (1008, 23) on the 1920 × 1080 output.
Recheck that position in the captures if GTK changes its header layout.
The GTK logs include Wayland input events.

## Limits and failures

A missing package, incompatible River, build error or unavailable network
during setup fails the command. Check the terminal output first. During
the session inspect `session.log`, `bus.log`, `gtk*.log`, `portal*.log` and
`wm.log` for missing interfaces, unexpected activation, timeouts or failure
to dismiss. The script copies available evidence and removes its own
container on exit. Retry with a new directory.

This gate requires the GTK color-scheme mapping, Settings.ReadOne and
FileChooser.OpenFile. It offers no fallback for older portals. It covers
one unsandboxed synthetic client and one pending request. File grants,
document export/FUSE, parent window handles, ScreenCast, Screenshot,
RemoteDesktop, secrets, bus restart and recovery of arbitrary applications
are outside this scope. The chooser captures show only the nested display.
