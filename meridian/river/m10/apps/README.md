# M10 · Field Notes and Files

Install `apps.py` and `m15/keys.py` together in `/opt/meridian`. Run as the guest user with
HOME on persistent storage, the session's Wayland environment, GTK 3 and
PyGObject. Neither app needs the shell control socket.

- `python3 -Bu /opt/meridian/apps.py notes` opens the editor at the end of
  `~/Documents/Field notes.txt`. Ctrl+S saves. Esc and window close offer
  Cancel, Discard or Save for a dirty buffer. Esc cancels that prompt.
  An unreadable note stays read-only until Retry succeeds.
- `python3 -Bu /opt/meridian/apps.py files` lists visible Documents entries
  with Field notes.txt selected first when present. Click or use arrow keys
  to preview. Ctrl+R refreshes and Esc closes. The scan samples the first
  128 entries, always checks for the note separately and shows up to 128 rows.
  Nothing launches or executes.

Stdout carries flushed lines only. `RESTORED` follows a nonempty note load
or preview and may precede `READY`. `READY` fires once after loading and
keyboard focus. Notes focuses the editor on success or Retry on a read error.
Either releases the launch queue. Retry only attempts another read. `SAVED` follows successful
file and directory sync. The supervisor owns the closed event.

Document I/O runs on a worker. Both windows accept regular UTF-8 text up
to 64 KiB without NULs and refuse symlinks. Saves lock Documents, sync a
private sibling, recheck the original identity, metadata and contents, then
atomically link a new note or replace an existing one and sync Documents.
A conflicting edit leaves the buffer available to copy. The lock is advisory.
An unrelated writer ignoring it can still race the final comparison and
replacement of an existing note.

## Integration checks

From this directory, `python3 -B -m unittest -v test_apps` exercises storage
in temporary homes without GTK. In the guest, type two lines after Notes
READY, save, change another line and discard. Reopen Notes and Files and
verify both restore only the saved text. Tile all three windows and confirm
the close choices fit. Save another change in Notes and refresh Files.
