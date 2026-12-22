# Undo a draft without rewinding the window

A window can show a Cabinet track, an editor and a Player control together.
Each has its own owner. The window may remember which track was selected.
Only the editor can undo its typing, and a layout change cannot seek Player
or write a file.

## One open document

Keep one `DocumentHistory` with the live `Document`. Serialize deliberate edits
on the owner's worker. Each edit retains the previous draft allocation, up
to the history limit of 32 entries per direction. Use small documents and
group typing before recording. The ordinary `Document::edit` path retains no
history.

```rust
let edits = DocumentHistory::new(owner, document.clone());
let changed = edits.edit(document.snapshot().edit, replacement)?;
let next_edit = changed.edit;
let receipt = changed.receipt?;
let history = edits.history();
let checked = history.check(&receipt)?;
let outcome = history.undo(&receipt, &checked.revision)?;
let redo = outcome.inverse;
```

An edit can succeed even if another writer advances the draft before the
receipt is recorded. Publish the accepted edit revision first. If the inner
result fails, refresh and leave the edit in place. Never retry the write on
that account. The examples above assume the caller handles both errors.

The inverse checks and swaps the draft in one critical section. It advances
the edit revision and returns a new receipt for redo. A save alone leaves
the edit revision intact. Undoing a saved edit changes only the in-memory
draft. Saving again remains an explicit action, subject to external changes.
Call `history.boundary()` when abandoning a revision chain. Close the document
and drop its history when ending the session. Recovery gets a fresh history.

## What survives

Persist a collection anchor in the view and a document reference in the
checkpoint. After restart, authorize and open a fresh listing before resolving
the selected item. A missing item leaves no selection. A receipt, draft text,
file grant or a running preview never belongs in this file. Private draft
recovery is a separate, explicit owner choice.

The [workflow test](../crates/moonframe-desktop/tests/desktop_workflow.rs)
opens the real Cabinet provider three times. It saves a note, undoes a
later edit, restarts with a new track above the old one, then replaces the
selected track at its old path. It verifies the checkpoint contents, access
checks and the two different selection outcomes.

## Run the checks

```sh
cargo test -p moonframe-desktop --test document_history --test desktop_workflow
cargo run -p moonframe-providers --features desktop --example desktop_undo
```

The first command covers the draft and, on Unix, the filesystem workflow.
The second exercises [layout review](desktop-commands.md) in a temporary
workspace. It changes spacing, moves playback and types into a note before
undoing the spacing change. The example observes the workspace's actual
state. It needs no screen or audio device.
