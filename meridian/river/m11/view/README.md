# Meridian Tasks view

Install only `tasks.py` at `/opt/meridian/tasks.py`. The guest session runs
`/usr/bin/python3 -Bu /opt/meridian/tasks.py` as the desktop user with its
Wayland environment and a private stdout pipe. Uses M10's GTK 3, PyGObject,
Cairo bridge and DejaVu Sans. The worker owns Luau loading and storage.

Return or **Add** submits one line (120 UTF-8 bytes, 24 tasks maximum).
Type immediately to replace the selected submission with the next draft.
An acknowledgment clears only an unchanged, successfully submitted entry.
Click a row or tab to its checkbox and press Space. **Ctrl+D** toggles the
first row from anywhere. **Clear completed** removes checked rows.
**Esc** closes the window and discards unsubmitted text.

A background thread starts a fresh Python helper that arms Linux
`PR_SET_PDEATHSIG`, checks the parent PID and execs `/usr/bin/meridian-tasks`
without arguments with `HOME=/home/meridian`. Separate nonblocking pipes
carry one request at a time (1,024 bytes out, 32,768 back, including LF).
The thread waits for events indefinitely while idle. Startup allows 15 s,
writes 1 s and replies 4 s. Closing interrupts startup and lets a submitted
edit finish within its deadline. Cleanup closes stdin, then escalates to
TERM and KILL if needed and reaps the child.

Only the renderer writes supervisor markers. A nonempty initial view yields
`RESTORED` before `READY`, which needs a valid view and mapped, focused
entry. GTK queues `SAVED` only after applying a successful revision,
updating the entry and enabling the next action. The I/O thread writes
both markers to stdout. Worker errors leave the revision unchanged.
Protocol or transport failure disables actions until reopen. No task
content is logged.

From the repo root, `python3 -B -m unittest discover -s meridian/river/m11/view`
uses synthetic replies and mocked I/O without GTK, a guest or user files.
In the guest, check widths 320–1280 at 720 high, wrapped labels, scrolling,
keyboard focus and pointer toggles. Add “morning tide”, toggle it, close,
reboot and confirm it restores checked. Toggle it back and close again.
