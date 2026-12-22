# Meridian desktop

Install `shell.py` alongside the root-owned `registry.py` and `apps.json`
in `/opt/meridian`. The catalog sets row and tab order, text, shortcuts
and artwork. App requests carry only a catalog ID. Run with Python 3 as
the desktop user on River. The window uses GTK 3, PyGObject with the Cairo
bridge, Pycairo, PangoCairo and DejaVu Sans. The illustration and icons are
drawn locally. The launcher needs no access to notes or task data.

## Session protocol

Pass a connected Unix `SOCK_SEQPACKET` descriptor in `MERIDIAN_FD`.
Send the actual initial state **before** waiting for `READY`. An empty
desktop starts with this record.

```json
{"running":[],"other":[],"desk":1,"focused":null,"notice":""}
```

The shell maps on the first valid snapshot and prints `READY` once after
drawing. Each update replaces the whole state. `running` lists active
desk IDs and `other` lists inactive desk IDs, both in catalog order,
including launch reservations. Each list holds up to three distinct apps.
An ID cannot appear on both desks. `desk` is the integer 1 or 2. `focused`
is a member of `running`, or null for the launcher or unknown focus.
`notice` is a string. Records must be UTF-8 JSON shorter than 1024 bytes.

Send a snapshot after every request, including rejections, and when
actual focus changes. The shell allows one outstanding request and
never predicts the resulting desk, membership or app focus. The GLib
watch exits on socket loss or invalid state. The session enforces global
single instances, desk limits, focus and safe shutdown.

| Launcher action | Example request |
| --- | --- |
| Open an available app here | `{"action":"launch","app":"tasks"}` |
| Focus an existing app on either desk | `{"action":"focus","app":"tasks"}` |
| Select a desk | `{"action":"desk","desk":2}` |
| Cycle forward | `{"action":"cycle","direction":1}` |
| Cycle backward | `{"action":"cycle","direction":-1}` |
| Focus the launcher | `{"action":"home"}` |
| Power off | `{"action":"shutdown"}` |

## Using the launcher

The shared launcher stays visible on both desks. Its teal desk selector
marks the active desk. Each badge counts occupied slots out of three.
Click a selector or use **Alt+1** and **Alt+2** to switch. The session
restores the last app on that desk or focuses the launcher if empty.
**Alt+Tab** and **Alt+Shift+Tab** cycle apps on the active desk with
wraparound, starting with the first or last app from the launcher.
**Alt+Space** returns to the launcher.

With the shell focused, **N** opens Field Notes, **F** opens Files,
**T** opens Tasks, **C** opens Convert, **A** opens Tally and **S** opens Split.
Clicking a row uses the same action as its letter key. **Current** marks
the focused app. **Running** identifies another app on this desk and
**Desk 1** or **Desk 2** identifies an app on the other desk. All three
remain clickable at capacity. Activating an app on the other desk switches
to it without moving or reopening the app.

Click the search field or press **/** or **Ctrl+K**. Results filter
immediately by title, ID or description, ignoring case and surrounding
whitespace. **Enter** activates the first match in catalog order.
A blocked first match stays blocked. **Esc** clears the query and
leaves the field. While editing, launcher shortcuts are suspended,
including app letters and **Q**. Tab through matching rows to choose a
different result. Successful request submission clears the app search.

At three occupied slots on the current desk, unopened apps read
**At limit** and ignore clicks and shortcuts. This keeps each tile at
least 320 px wide on the 1280 px output. Switch desks or press **Esc**
in an app to close it. **Q** and **Power off** work only with both
desks empty and no outstanding request.

## Verification

Run host tests from the repository root with
`python3 -B -m unittest discover -s meridian/river/m10/shell`.
For guest verification, check the mapped marker, pointer and keyboard launches,
blocked shutdown while either desk is occupied, recovery on close and
immediate exit on session disconnect. Check the launcher at 1280, 640,
426 and 320 px wide at 720 px tall. Below 420 px the footer stacks so
the notice and power control each have their own line. Check that the
landscape, selectors, search, six rows and footer stay visible together.
Close a tile to check the wider layout returns.
With a longer catalog or a shorter output, Tab through the list and scroll
with the pointer. The focused row should stay in view and the footer fixed.

Fill Desk 1, open an app on Desk 2, then return to Desk 1 and activate
the Desk 2 row. Verify that the original app and its data remain intact.
Click different app tiles to verify **Current** follows real focus.
Exercise forward and backward cycling from the launcher and an app.
Search for `bill`, `to-dos`, a missing name and `q`. Verify that typing
does not trigger shortcuts, that results do not move the search field,
that Enter focuses a running match across desks, and that Escape restores
all rows. Hover over a row to check that no tooltip obscures the controls.

In Split, enter `12` to see `$6.00` per person, then try `12.01` to see
one person pay the extra cent. Check `0.01` for three people, invalid
precision such as `1.234`, and the $999,999.99 upper bound. The buttons
stop at 1 and 99 people. Reopening starts with a blank bill for two.
