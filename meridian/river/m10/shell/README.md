# Meridian desktop

Install `shell.py` alongside the root-owned `registry.py` and `apps.json`
in `/opt/meridian`. The catalog sets row and tab order, text, shortcuts
and artwork. Requests carry only an app ID. Run with Python 3 as
the desktop user on River. The window uses GTK 3, PyGObject with the Cairo
bridge, Pycairo, PangoCairo and DejaVu Sans. The illustration and icons are
drawn locally. The launcher needs no access to notes or task data.

Pass a connected Unix `SOCK_SEQPACKET` descriptor in `MERIDIAN_FD`. Send
`{"running":[],"notice":""}` with the actual initial state **before** waiting
for `READY`. The shell maps on the first valid snapshot and prints that line
once after drawing. Each update replaces the whole state. Send a snapshot
on launch failure too, since input waits for the next update after a request.
The GLib watch exits the shell on socket loss or invalid state. The session
remains responsible for enforcing single instances and safe shutdown.

With the shell focused, **N** opens Field Notes, **F** opens Files,
**T** opens Tasks, **C** opens Convert, **A** opens Tally and **S** opens Split.
Clicking the checklist row sends the same
`{"action":"launch","app":"tasks"}` request as **T**.
Running rows show status only. At three apps, including queued launches,
the other rows read **At limit** and ignore clicks and shortcuts. This keeps
each tile at least 320 px wide on the 1280 px output. Click a visible app
tile to use it and press **Esc** there to close it. Once the supervisor
releases that tile, choose any available row. **Q** and **Power off** work
only with no running apps and no outstanding request.

Run host tests from the repository root with
`python3 -B -m unittest discover -s meridian/river/m10/shell`.
For guest verification, check the mapped marker, pointer and keyboard launches,
blocked shutdown while any app is open, recovery on close and immediate exit
on session disconnect. Check the launcher at 1280, 640, 426 and 320 px wide
at 720 px tall. Below 420 px the footer stacks so the notice and power
control each have their own line. Check that the landscape, six rows and
footer stay visible together. Close a tile to check the wider layout returns.
With a longer catalog or a shorter output, Tab through the list and scroll
with the pointer. The focused row should stay in view and the footer fixed.

In Split, enter `12` to see `$6.00` per person, then try `12.01` to see
one person pay the extra cent. Check `0.01` for three people, invalid
precision such as `1.234`, and the $999,999.99 upper bound. The buttons
stop at 1 and 99 people. Reopening starts with a blank bill for two.
