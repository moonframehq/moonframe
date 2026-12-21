# M10 guest session

Install `session.py`, the unchanged M09 supervisor as `base_session.py`,
`shell.py` and `apps.py` together in `/opt/meridian`. Run
`python3 -Bu /opt/meridian/session.py` with M09's clean seatd environment,
UID 1000, persistent `HOME=/home/meridian`, and both `meridian.lab=1` and
`meridian.m10=1` on the kernel command line.

The supervisor authenticates River's socket and passes it to the plain WM
on stdin. It waits for binding, output and the empty render before starting
the shell. Only the shell inherits `MERIDIAN_FD`, a private Unix seqpacket
socket. Each packet is one UTF-8 JSON object under 1024 bytes. The only
requests are `{"action":"launch","app":"notes"}`, the same for `files`,
and `{"action":"shutdown"}`. Replies are full snapshots such as
`{"running":["notes"],"notice":""}`.

Each GTK process owns one toplevel. Launches are serialized until ready to
associate each app with its WM window ID. Both apps can then run together.
Wait for `M10 READY` before N or F. App markers are `M10 NOTES READY`,
`M10 NOTES SAVED`, `M10 NOTES RESTORED` and `M10 NOTES CLOSED`. Files uses
`FILES` and never emits `SAVED`. Restoration can precede readiness.
Only the supervisor writes markers. Child diagnostics are discarded.

After Esc, wait for `CLOSED`. The supervisor reaps the process and drains
stdout. For a known window it also waits for its WM close, renewed focus
and a completed render. With no other app open, focus is back on the shell.
With two apps, plain WM stacking determines which remaining window has focus.
Q requires no apps and terminates the shell. The supervisor waits for the
WM's `finished` and clean exit before terminating and reaping River.

Boot and app startup each allow 60 seconds. Idle sessions block on events.
App close and session shutdown allow 10 seconds. Cleanup uses bounded waits
and never signals a reaped PID.

Run `python3 -B -m unittest discover -s meridian/river/m10/session` from
the repository root. The tests simulate process, socket and WM events.
Keyboard delivery, actual GTK rendering and persistence require the guest.
