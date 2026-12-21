# M10 guest session

Install `session.py`, the unchanged M09 supervisor as `base_session.py`,
`shell.py`, `apps.py`, `render.py`, `controls.py`, `m14/registry.py` and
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

## Session protocol

The supervisor authenticates River's socket and passes it to the plain WM
on stdin. It waits for binding, output and the empty render before starting
the shell. Only the shell inherits `MERIDIAN_FD`, a private Unix seqpacket
socket. Each packet is one UTF-8 JSON object under 1024 bytes. The only
requests are `{"action":"launch","app":"notes"}` with any catalog ID in
`app`, and `{"action":"shutdown"}`. Replies are full snapshots such as
`{"running":["notes"],"notice":""}`.

Each GTK process owns one toplevel. The supervisor queues distinct launches
in order until each app is ready and has a WM window ID. The session reserves
up to three app tiles beside the launcher. A queued launch immediately appears
in `running` and counts toward the limit, duplicate check and shutdown veto.
Additional requests at capacity are rejected, never deferred to a later close.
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
With other apps open, plain WM stacking determines focus. A crashed renderer
also produces `M10 TASKS CLOSED` after cleanup and can be launched again.
Q requires no apps and terminates the shell. The supervisor waits for the
WM's `finished` and clean exit before terminating and reaping River.

Boot and app startup each allow 60 seconds. Idle sessions block on events.
App close and session shutdown allow 10 seconds. Cleanup uses bounded waits
and never signals a reaped PID.

The noninteractive `meridian.verify=1` shutdown check requires the Field Notes
fixture. For a Tasks-only run, omit that flag and use the Tasks markers.

From `meridian/river`, run `python3 -B -m unittest discover -s m14` and
`python3 -B -m unittest discover -s m10/session`. The tests validate the
catalog and simulate process, socket and WM events.
Keyboard delivery, actual GTK rendering and persistence require the guest.
