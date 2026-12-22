# Shared scene worker

Start one `/usr/bin/meridian-ui APPID` process per client. Only the binary
entry point selects a trusted app directory under `/opt/meridian/apps`.
Each process opens its own `main.luau` in a fresh Workspace. The host
restores and saves checkpoints for Tasks and Tally. Convert and Split stay transient.
The host writes only scene JSON to stdout. Keep trusted apps free of
`log` calls and discard worker stderr in the adapter.

Read the startup frame, then send one request at a time with the latest
revision and a target copied verbatim from a rendered control. For example,

```json
{"revision":0,"target":"input:entry","event":"change","value":"12"}
{"revision":1,"target":"button/0/1","event":"click"}
```

Each line is UTF-8 JSON including LF, at most 4096 bytes in and 65536 out.
An accepted event advances the revision once, even if the display stays
the same. A rejected request repeats the current scene and revision with
a nonempty error. Close stdin to stop the worker.

Only successful replies may include a top-level `state` string.

- `restored` marks startup from a valid checkpoint, including an empty one.
  The renderer emits RESTORED before READY.
- `saved` marks a changed checkpoint written successfully. The renderer
  emits SAVED in place of UPDATED.
- `unavailable` marks read-only startup. Show a warning and keep controls
  disabled. The host also blocks every route.

Ordinary edits and transient scenes omit `state`. An accepted transient
update emits UPDATED. A rejection never repeats a previous marker.

An enabled button with `"repeatable":true` allows a queued group.
Only persistent Tally accepts an optional integer `repeat` from 2 through
32 on clicks of its enabled Add and Subtract buttons. Omit the field for
a single click. For example, with Add at the illustrated target,

```json
{"event":"click","revision":0,"target":"button/1/0","repeat":5}
```

Each click runs in Luau and records its own Undo step. The worker checks
the current route before each click and stops when the button becomes
disabled. It validates the final scene and saves one checkpoint before
returning one ordinary `saved` reply with one revision increment. A stale
revision, invalid count, extra field or unsupported control rejects the
whole request before dispatch. A changed action, invalid view or failed
save retires the VM and leaves the last published revision on screen.

A titled panel supplies the envelope. Its children start at depth one,
with at most eight levels and 128 nodes across the whole scene. Rows,
columns, text, buttons and inputs accept one optional class from
`eyebrow`, `muted`, `result`, `card`, `primary`, `danger`, `accent`.
Dividers always have empty style. Inputs require a controlled single-line
value of at most 256 UTF-8 bytes. Only enabled rendered controls can
dispatch. Local message names are nonblank single-line strings up to
128 UTF-8 bytes. Buttons take a string or an exact one-field map such as
`{ action = "add" }` or `{ action = "clear" }`. The client never sends
Luau messages.

Use unique, stable IDs. Input IDs are nonblank single-line strings.
Checkbox IDs accept ASCII letters, digits, dots, underscores and hyphens. The entire target, including
`input:` or `check:`, must fit in 128 bytes. Duplicate targets invalidate
the scene even when disabled. Keep ordinary buttons in stable positions
because their targets use tree paths.

```luau
ui.input { id = "task", value = s.draft, change = "edit", submit = "add" }
ui.button { "Pack", class = "check", msg = { action = "toggle:1", done = false, id = "row-1" } }
```

The input advertises `"submit":true` when enabled and configured. Return
queues a submit after preceding changes. Only change carries a value.
Submit sends the local string directly since the app already has the draft.
The special button class consumes exactly the three fields shown above.
Keep the ID with its row even if the action changes when another row goes
away. The renderer sees only the projected control.

```json
{"kind":"checkbox","target":"check:row-1","style":"","label":"Pack","checked":false,"disabled":false}
```

A checkbox sends a click. Ctrl+D clicks the first enabled checkbox.
For example, a client can send the following requests in sequence if
each previous request succeeded and the targets remain enabled.

```json
{"revision":0,"target":"input:task","event":"change","value":"Pack"}
{"revision":1,"target":"input:task","event":"submit"}
{"revision":2,"target":"check:row-1","event":"click"}
```

Invalid initial views fail startup. If an update breaks the view or
exceeds the reply budget, the worker retains the last published scene
and rejects further events until restarted. Both success and error
frames must fit before a revision can be published.

From `meridian/river`, `cargo test --locked --bin meridian-ui` exercises
temporary Luau apps through the same pipe handler without a display.
