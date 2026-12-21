# Meridian desktop

Install only `shell.py` at `/opt/meridian/shell.py`. Run with Python 3 as
the desktop user on River. The window uses GTK 3, PyGObject with the Cairo
bridge, Pycairo, PangoCairo and DejaVu Sans. The illustration and icons are
drawn locally. No image files, command launcher or filesystem access to
notes are needed.

Pass a connected Unix `SOCK_SEQPACKET` descriptor in `MERIDIAN_FD`. Send
`{"running":[],"notice":""}` with the actual initial state **before** waiting
for `READY`. The shell maps on the first valid snapshot and prints that line
once after drawing. Each update replaces the whole state. Send a snapshot
on launch failure too, since input waits for the next update after a request.
The GLib watch exits the shell on socket loss or invalid state. The session
remains responsible for enforcing single instances and safe shutdown.

With the shell focused, **N** opens Field Notes and **F** opens Files.
Running rows show status only. Click a visible app tile to use it and press
**Esc** there to close it. **Q** and **Power off** work only with no running
apps and no outstanding request.

Run host tests from the repository root with
`python3 -B -m unittest discover -s meridian/river/m10/shell`.
For guest verification, check the mapped marker, pointer and keyboard launches,
the full, half and three-column layouts, blocked shutdown while either app is
open, recovery on close and immediate exit on session disconnect.
