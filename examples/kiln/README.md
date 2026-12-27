# Kiln

Sandboxes for coding agents, live, beside the issues those agents work
through. Two near-black halves, and colour only where it means a state.

```sh
moonframe app link examples/kiln
moonframe --profile kiln
```

- **Sandboxes**, on the left: how many run now, how many were created over
  the range and in the last second; a square for each of up to a thousand,
  amber while it starts, blue while it runs, grey as it stops; a bar for
  every three seconds; and the newest in a table, by status or by a search
  on their id. Show one from the table in the grid, or stop it.
- **Time**: pause on a moment and step back and forward through the last
  five minutes, five seconds at a time (⌘P, ⌘[ and ⌘]); the last 1, 5 or 15
  minutes (⌘1 to ⌘3).
- **Issues**, on the right: Todo, In Progress and Done, whose cards move by
  themselves as agents plan, edit, test and open a pull request. Drag a
  card to another column, add one with +, narrow the board under Filter.

The data is **simulated** by two Rust crates built to WebAssembly components
and run sandboxed: `providers/fleet` (four updates a second) and
`providers/issues`. Replace them to read a real platform and tracker; the
header of each `src/lib.rs` documents the shape of what it publishes.

Its own components are in `components/`: `cell-grid`, `time-bars` and
`issue-card`. The grid is one `ui.cells`, drawn from a string with a
letter for each square. Cards fade and slide as they leave a column and arrive in
the next; they don't fly between the two.
