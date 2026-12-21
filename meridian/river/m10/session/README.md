# M10 guest session

Install `session.py`, the unchanged M09 supervisor as `base_session.py`,
`shell.py`, `apps.py` and `tasks.py` together in `/opt/meridian`. Tasks also
needs `/usr/bin/meridian-tasks` and the trusted app in `/opt/meridian/tasks`.
Run `python3 -Bu /opt/meridian/session.py` with M09's clean seatd environment,
UID 1000, persistent `HOME=/home/meridian`, and both `meridian.lab=1` and
`meridian.m10=1` on the kernel command line.

The supervisor authenticates River's socket and passes it to the plain WM
on stdin. It waits for binding, output and the empty render before starting
the shell. Only the shell inherits `MERIDIAN_FD`, a private Unix seqpacket
socket. Each packet is one UTF-8 JSON object under 1024 bytes. The only
requests are `{"action":"launch","app":"notes"}`, the same for `files` or
`tasks`, and `{"action":"shutdown"}`. Replies are full snapshots such as
`{"running":["notes"],"notice":""}`.

Each GTK process owns one toplevel. The supervisor queues distinct launches
in order until each app is ready and has a WM window ID. All three apps can
then run together. Wait for `M10 READY` before N, F or T.
App markers are `M10 NOTES READY`,
`M10 NOTES SAVED`, `M10 NOTES RESTORED` and `M10 NOTES CLOSED`. Files uses
`FILES` and never emits `SAVED`. Restoration can precede readiness.

T launches `/usr/bin/python3 -Bu /opt/meridian/tasks.py`. The renderer owns
the Rust worker and its private pipes. On a nonempty list expect
`M10 TASKS RESTORED` before `M10 TASKS READY`. Each durable change produces
`M10 TASKS SAVED`. Only the supervisor writes serial markers. It discards
diagnostics and never forwards task text to the shell or console.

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
