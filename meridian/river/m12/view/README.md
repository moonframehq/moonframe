# Meridian shared Wayland renderer

Install `render.py` at `/opt/meridian/render.py`. No additional Python
modules are needed beyond M10's GTK3, PyGObject and standard library.

The session starts `/usr/bin/python3 -Bu /opt/meridian/render.py APPID`.
The renderer forwards the ID to `/usr/bin/meridian-ui`. Rust owns app
selection, Luau loading, scene projection and event authorization.

The renderer handles row, column, divider, text, input and button nodes.
Styles are shared across applications. Controls retain their GTK widgets
by kind and opaque target. Unchanged input values leave native selection,
cursor and editing state untouched.

The first enabled input requesting focus wins, followed by the first
enabled button. Tab and Shift+Tab navigate. Space activates a focused
button. Escape closes the window.

One request is in flight at a time. Consecutive edits to an input within
a batch coalesce to its latest value. Clicks separate batches. Every
queued action is checked against the latest accepted scene before sending.
Rejected changes retain editable drafts and cancel dependent clicks.

A background thread owns worker creation, nonblocking pipes, deadlines,
supervisor markers and child cleanup. Linux PR_SET_PDEATHSIG is armed
before exec. Startup allows 15 seconds, writes one second and replies
four seconds. Idle operation waits indefinitely for events or disconnect.

Only READY and UPDATED are written to the supervisor. READY requires a
valid initial scene and mapped, active, focused window. UPDATED follows
each successfully applied action. Worker or protocol failure closes
the client. No app content is logged or persisted.

Run display-independent tests from the repository root:

    python3 -B -m unittest discover -s meridian/river/m12/view

Guest verification should cover both apps simultaneously at widths of
320, 480, 720 and 1280 pixels, keyboard and pointer activation, rapid
typing, replacement selection, Tab traversal, worker death, Escape and
independent window closure.
