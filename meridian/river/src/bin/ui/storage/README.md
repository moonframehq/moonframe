# Meridian app checkpoints

Call `Storage::open(home, id)` in the worker and keep the handle alive for
the session. The home must be an absolute, user-owned 0700 directory.
Only two IDs have storage.

| ID | Locked directory | File in that directory | Example bytes |
| --- | --- | --- | --- |
| `tasks` | Home | `.meridian-tasks.json` | `[["Collect mail",false]]` |
| `tally` | `$HOME/.meridian-tally` | `.meridian-tally.json` | `{"count":15,"step":5}` |

M11 and M13 Tasks share the same lock and file. Tasks accepts up to 24
nonblank single-line labels, each at most 120 UTF-8 bytes. Row IDs and
draft text stay in the Workspace. Tally creates its private 0700 directory
on first open and syncs the parent. It stores an integer count from 0 through
999999 and a step of 1, 5 or 10. Undo history lasts for one session.

`load()` returns the last accepted checkpoint. A missing file gives `None`.
An empty task list or zero count still gives `Some` and should be restored.
A busy lock, invalid path, unsafe permissions or invalid data fails
`open`. Show the read-only warning and preserve the existing file.
Files must be user-owned, single-link, regular 0600 files of at most
8192 bytes. The reader requires an exact round trip to compact JSON,
including field order and no trailing newline.

Call `save` only when the durable fields change. The worker verifies the
directory and previous checkpoint, writes and syncs a private sibling,
reads it back, checks again for conflicts, atomically renames it and syncs
the locked directory. Report `saved` only on success. A final sync error
can leave the replacement visible after restart. Locks are advisory.
Another same-user process ignoring the lock can race the final comparison
and rename.

Run from `meridian/river` on Linux or macOS with the storage module wired
into the UI worker.

```sh
cargo test --locked --bin meridian-tasks
cargo test --locked --bin meridian-ui ui::storage
```
