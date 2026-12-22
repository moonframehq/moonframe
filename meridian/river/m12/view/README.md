# Meridian shared Wayland renderer

Install the runtime files side by side, readable by the session user.

| Source in `m12/view` | Guest destination |
| --- | --- |
| `render.py` | `/opt/meridian/render.py` |
| `controls.py` | `/opt/meridian/controls.py` |
| `../../m15/keys.py` | `/opt/meridian/keys.py` |

The session starts `/usr/bin/python3 -Bu /opt/meridian/render.py APPID`.
The isolated `-IBS ... --worker PARENT APPID` path skips the sibling module
and GTK and execs `/usr/bin/meridian-ui` after arming Linux PR_SET_PDEATHSIG.
The existing GTK3, PyGObject and Python standard library suffice. Rust owns
app selection, Luau loading, projection, authorization and persistence.

## Controls

Row, column, divider, text, input, button and checkbox nodes share one
renderer. Native controls retain their widgets by kind and opaque target
even when siblings move or have identical captions. Labels wrap, and the
native check button exposes its name, checked state and sensitivity to
assistive technology. Scene reconciliation suppresses input callbacks.

The first enabled input requesting focus wins, followed by the first
enabled button and then the first enabled control. Tab and Shift+Tab move
focus. Space or a pointer click activates a button or checkbox. Ctrl+D
toggles the first enabled checkbox in scene order without moving focus.
Checkboxes send only a revisioned `click` to their own target.

Return in an input with `"submit":true` reserves its nonempty draft once
and clears the entry locally for the next draft. The renderer waits for
preceding edits and checks the acknowledged value before sending `submit`
with only the current revision and target. Holding Return on the cleared
entry cannot enqueue another submission. Unchanged text leaves the native
cursor, selection and input method alone.

Only one request is in flight. Consecutive edits within a batch coalesce
by input. Clicks and submissions separate batches. Queued actions are
rechecked against each reply. A rejected request cancels dependent
activations, displays the error and keeps the latest draft editable.
When a button advertises `"repeatable":true`, adjacent identical clicks
already in the queue share a request. The first click never waits for more.
The client checks the latest scene again before sending a group.
A failed submit restores the previous value unless newer edits exist.
If an edit arrives while the last task is saving, the disabled input
keeps the newer draft locally. Clearing completed tasks frees a slot
and sends the edit to the worker. The user still has to submit it.
Removing the input discards that draft.

Escape and window-manager close wait for outstanding requests. A rejection
during that wait cancels close. Closing never submits a draft by itself.

## Lifecycle

A background thread owns worker creation, nonblocking pipes, deadlines,
supervisor markers and child cleanup. Startup allows 15 seconds, writes
one second and replies four seconds. Idle operation sleeps until an event
or disconnect. A failed startup exits with failure. After startup a lost
worker leaves the window disabled with a visible warning until closed.

A valid initial scene and mapped, active, focused window produce `READY`.
Initial `restored` emits `RESTORED` immediately before `READY`, including
for empty checkpoints. Initial `unavailable` shows a read-only warning and
disables all controls. Accepted replies emit `SAVED` for `saved` and
`UPDATED` otherwise. Rejections emit neither. The renderer never logs or
persists app content.

## Verification

Run display-independent tests from the repository root.

    python3 -B -m unittest discover -s meridian/river/m12/view

Guest checks should cover Convert, Tally and Tasks at 320, 480, 720 and
1280 pixels. Try typing two entries separated by Return without pausing,
toggling duplicate labels by pointer, Space and Ctrl+D, removing a sibling
while editing, and closing immediately after a save request. Check restored
and unavailable startup, rejected writes, worker loss, independent window
closure and the marker order above.
