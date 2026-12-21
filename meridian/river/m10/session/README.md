# M10 guest session

Install `session.py`, the unchanged M09 supervisor as `base_session.py`,
`shell.py`, `apps.py`, `render.py`, `controls.py`, `m15/keys.py`, `m14/registry.py` and
`m14/apps.json` side by side in `/opt/meridian`. Install each saved app
and panel's trusted chunk at `/opt/meridian/apps/<id>/main.luau` for
`/usr/bin/meridian-ui`. Keep the bundle and its directories root-owned
and unwritable by the desktop user. Omit M11's standalone Tasks renderer
and worker from the image.
Run `/usr/bin/python3 -Bu /opt/meridian/session.py` with M09's clean seatd environment,
UID 1000, persistent `HOME=/home/meridian`, and both `meridian.lab=1` and
`meridian.m10=1` on the kernel command line.

## M14 catalog

The shell and supervisor import the same registry at startup. It reads only
the adjacent `apps.json`, without scanning the home directory. Its array
order determines launcher and snapshot order. Invalid catalogs stop startup.
The UTF-8 file is limited to 16 KiB and 1–12 entries. Each entry has exactly
six string fields, each appearing once.

- `id` is unique and matches `[a-z][a-z0-9-]{0,23}`. The supervisor reserves
  `river`, `wm`, `shell`, `control`, `signals` and `shutdown`.
- `title` and `detail` allow up to 32 and 64 printable characters respectively.
  Each needs a letter or number and no leading or trailing spaces.
- `key` is a unique uppercase ASCII letter. Q remains reserved for shutdown.
- `icon` can reuse any of `notes`, `files`, `tasks`, `convert`, `tally` or `split`.
- `kind` must match the built-in policy. Only Notes and Files are `native`,
  only Tasks and Tally are `saved`, and all other IDs must use `panel`.
  A new panel needs a bundled transient Luau app. The catalog cannot specify
  commands, paths, arguments or storage permissions.

## M15 desktop protocol

The supervisor authenticates River's socket and passes it on stdin to
`meridian-river --desktop`. A private Unix datagram socket occupies the WM's
stderr descriptor. Its peer stays in the supervisor. The WM receives ASCII
`view FOCUS HIDDEN...` datagrams without a newline. `FOCUS` is a positive
creation ID and zero to three following IDs identify the inactive desk's
windows. The shared launcher is always ID 1 and always visible. For example,
`view 4 2 3` focuses window 4 and hides windows 2 and 3. The WM keeps its
existing stdout traces. Window counts include hidden windows.

The private socket preserves datagram order. The supervisor counts successful
sends and River counts valid views, including superseded requests. On applying
the latest view River prints `view_applied count=N` before the corresponding
focus, manage and render traces. The supervisor reserves new apps immediately
but waits to spawn them until that render completes. Earlier renders cannot
consume a newer cycle request.

The supervisor waits for binding, output and the empty render before starting
the shell. Only the shell inherits `MERIDIAN_FD`, a private Unix seqpacket
socket. Each packet is one UTF-8 JSON object under 1024 bytes. Requests use
exact fields and reject duplicate keys, unknown IDs, extra fields, booleans
and floats in integer positions.

| Request | Effect |
| --- | --- |
| `{"action":"launch","app":"notes"}` | Reserve and launch a catalog app on the current desk |
| `{"action":"focus","app":"tasks"}` | Switch to the app's desk and focus its window |
| `{"action":"desk","desk":2}` | Select desk 1 or 2 and restore its last available app |
| `{"action":"cycle","direction":1}` | Cycle through current apps in catalog order, with `-1` for reverse |
| `{"action":"home"}` | Focus the shared launcher on the current desk |
| `{"action":"shutdown"}` | End the session only when both desks are empty |

Each request receives a full state snapshot, including rejected requests.
The supervisor also publishes membership and confirmed focus changes.

```json
{"running":["tasks"],"other":["convert"],"desk":1,"focused":"tasks","notice":""}
```

`running` and `other` list reservations on the active and inactive desks in
catalog order. `focused` is an active app ID or `null` for the launcher or
unknown focus. A completed WM manage/render confirms keyboard focus,
including pointer changes and fallback after a close. Focusing the launcher
preserves the last app remembered for that desk. Switching to an empty desk
focuses the launcher. Cycling from the launcher selects the first or last app
according to direction and wraps within the current desk.

Each GTK process owns one toplevel. The supervisor queues distinct launches
in order until each app is ready and has a WM window ID. Each desk reserves
up to three app tiles beside the shared launcher. An app has one instance
across both desks. A queued launch immediately appears in the snapshot and
counts toward capacity, duplicate checks and the shutdown veto. The
reservation lasts through process reap and WM cleanup. Additional requests
at capacity are rejected. Navigation during serialized startup receives a
notice and leaves reservations in place.

Both channels use the existing selector. A busy WM retains one pending view,
which newer navigation replaces. A retry rebuilds the datagram from current
live IDs. The active desk changes after a successful send. A failed send
reports a notice with the previous desk intact. Launches wait for a pending
switch to clear via a rejection notice. A busy launcher receives the latest
full snapshot when writable. The supervisor pauses request reads while that
snapshot is pending and continues servicing WM and child events.

Alt+1 and Alt+2 select a desk. Alt+Tab and Alt+Shift+Tab cycle forward and
backward. Alt+Space focuses the launcher. The launcher sends socket requests.
App renderers write exact `DESK 1`, `DESK 2`, `NEXT`, `PREV` or `HOME` lines
on stdout. Only the focused, ready, live app can invoke those shortcuts.
Navigation produces no new serial markers.

## App lifecycle

Wait for `M10 READY` before N, F, T, C, A or S.
App markers are `M10 NOTES READY`,
`M10 NOTES SAVED`, `M10 NOTES RESTORED` and `M10 NOTES CLOSED`. Files uses
`FILES` and never emits `SAVED`. Restoration can precede readiness.

The supervisor runs `/usr/bin/python3 -Bu` with `/opt/meridian/apps.py`
for native apps and `/opt/meridian/render.py` for saved apps and panels.
The only script argument is the validated catalog ID. Each renderer owns
its worker and private pipes. Only the supervisor writes serial markers.
It waits for the mapped window before announcing readiness and forwards
only exact marker lines under the corresponding app name.

- Tasks and Tally report `RESTORED` before `READY` for an existing valid
  checkpoint, even an empty task list or a zero count. A successful durable
  change produces `M10 TASKS SAVED` or `M10 TALLY SAVED`. The supervisor
  ignores `UPDATED` from both, so typing a draft or selecting the current
  step leaves the serial console quiet. If storage is unavailable at startup,
  the app shows a read-only warning.
- In Tasks, press Return or click Add to save a nonblank single-line task
  of up to 120 UTF-8 bytes. Duplicate labels are allowed. Ctrl+D toggles
  the first enabled checkbox. Clear completed frees space at the 24-row
  limit. Only labels and completion flags persist in the M11 format.
- Tally restores the count and step size. Undo starts empty on each launch.
- All panels report `UPDATED` after accepted changes, including
  `M10 CONVERT UPDATED` and `M10 SPLIT UPDATED`. Updates after the renderer's
  ready signal wait for the supervisor's `READY` marker. Closing a panel
  discards its state.

After Esc, wait for `CLOSED`. The supervisor reaps the process and drains
stdout. For a known window it also waits for its WM close, renewed focus
and a completed render. With no other app open, focus is back on the shell.
With other apps open, the WM reports the new visible focus. A crashed renderer
also produces `M10 TASKS CLOSED` after cleanup and can be launched again.
Q requires both desks empty and terminates the shell. The supervisor waits for the
WM's `finished` and clean exit before terminating and reaping River.

Boot and app startup each allow 60 seconds. Idle sessions block on events.
App close and session shutdown allow 10 seconds. Cleanup uses bounded waits
and never signals a reaped PID.

The noninteractive `meridian.verify=1` shutdown check requires the Field Notes
fixture. For a Tasks-only run, omit that flag and use the Tasks markers.

From `meridian/river`, run `python3 -B -m unittest discover -s m14` and
`python3 -B -m unittest discover -s m10/session`. The tests validate the
catalog and simulate process, socket and WM events, including workspace
reservations, focus changes, command backpressure, startup and close races.
Keyboard delivery, actual GTK rendering, window visibility and persistence
require the guest.
