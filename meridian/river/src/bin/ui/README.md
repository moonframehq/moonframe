# M12 scene worker

Start one `/usr/bin/meridian-ui APPID` process per client. Only the binary
entry point selects a trusted app directory under `/opt/meridian/apps`.
Each process opens its own `main.luau` in a fresh, nonpersistent Workspace.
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

A titled panel supplies the envelope. Its children start at depth one,
with at most eight levels and 128 nodes across the whole scene. Rows,
columns, text, buttons and inputs accept one optional class from
`eyebrow`, `muted`, `result`, `card`, `primary`, `danger`, `accent`.
Dividers always have empty style. Use local string messages for buttons
and changes. Inputs require a unique ID and controlled single-line value
of at most 256 UTF-8 bytes. Only enabled rendered controls can dispatch.

Invalid initial views fail startup. If an update breaks the view or
exceeds the reply budget, the worker retains the last published scene
and rejects further events until restarted. Both success and error
frames must fit before a revision can be published.

From `meridian/river`, `cargo test --locked --bin meridian-ui` exercises
temporary Luau apps through the same pipe handler without a display.
