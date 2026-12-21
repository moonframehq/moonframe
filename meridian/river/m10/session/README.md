# M10 guest session

Install `session.py`, the unchanged M09 supervisor as `base_session.py`,
`shell.py`, `apps.py` and `render.py` together in `/opt/meridian`. M13 uses
`/usr/bin/meridian-ui` for Tasks, Convert and Tally. Install their trusted
chunks at `/opt/meridian/apps/{tasks,convert,tally}/main.luau`. Omit M11's
standalone Tasks renderer and worker from the image.
Run `python3 -Bu /opt/meridian/session.py` with M09's clean seatd environment,
UID 1000, persistent `HOME=/home/meridian`, and both `meridian.lab=1` and
`meridian.m10=1` on the kernel command line.

The supervisor authenticates River's socket and passes it to the plain WM
on stdin. It waits for binding, output and the empty render before starting
the shell. Only the shell inherits `MERIDIAN_FD`, a private Unix seqpacket
socket. Each packet is one UTF-8 JSON object under 1024 bytes. The only
requests are `{"action":"launch","app":"notes"}`, the same for `files`,
`tasks`, `convert` or `tally`, and `{"action":"shutdown"}`. Replies are full snapshots such as
`{"running":["notes"],"notice":""}`.

Each GTK process owns one toplevel. The supervisor queues distinct launches
in order until each app is ready and has a WM window ID. The session reserves
up to three app tiles beside the launcher. A queued launch immediately appears
in `running` and counts toward the limit, duplicate check and shutdown veto.
Additional requests at capacity are rejected, never deferred to a later close.
Wait for `M10 READY` before N, F, T, C or A.
App markers are `M10 NOTES READY`,
`M10 NOTES SAVED`, `M10 NOTES RESTORED` and `M10 NOTES CLOSED`. Files uses
`FILES` and never emits `SAVED`. Restoration can precede readiness.

T, C and A launch separate instances of `/usr/bin/python3 -Bu /opt/meridian/render.py`
with one fixed argument, respectively `tasks`, `convert` or `tally`. Each owns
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
- Convert stays transient and reports `M10 CONVERT UPDATED` after accepted
  changes. Closing Convert discards its state.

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

Run `python3 -B -m unittest discover -s meridian/river/m10/session` from
the repository root. The tests simulate process, socket and WM events.
Keyboard delivery, actual GTK rendering and persistence require the guest.
