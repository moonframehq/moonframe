# Optional desktop commands

Only the root `main.luau` can declare commands. For example, add this field
to its existing `mod` table.

```lua
desktop = {
    commands = {
        {
            id = "audio.play-object", title_key = "player.play", scope = "app",
            accepts = { kind = "audio", representation = "audio/wav" },
            effect = "preview",
        },
    },
},
```

Moonframe reads up to 64 unique commands at load. Scope is `app` or
`document`. The first supported effect is `preview`. Unknown keys, invalid
media types and duplicate IDs reject the new declaration. The workspace keeps
the last valid module when parsing fails. The host must match the complete
declaration against a known handler and its policy before registering it.
A command declaration conveys no file access or permission to launch a program.

## Calling from Luau

Keep ordinary local controls available. Show the optional playback route when
`app.desktop.available and app.desktop.features.playback` is true. The default
is unavailable. A menu, key and button can use the same local message.
A `ui.declare_action` for that button uses the existing `send` effect.
The authorized view action still needs a current revision. A desktop request
requires control dispatch from its owner. Reserve semantic names starting
with `desktop.` for desktop actions. These messages can reach the owner via
its own control or an explicit shell menu forwarding. Provider messages,
ordinary sends and topic updates cannot invoke these actions. Only private
host replies may carry `desktop.request`.

```lua
return state, {
    { to = "app:desktop", msg = {
        method = "choose", request = "play-7",
        ticket = state.ticket, command = "audio.play-object",
    } },
}
```

Use a new request ID per action. A retry uses the original ID. Identifiers and
tickets use 1–128 ASCII letters, digits or `-_.:`. A ticket refers to a selection
in the host projection. The host rechecks it against the original owner and
entry. Only public flags belong in `app.desktop`.

An enabled host sends `{ desktop = { request, op, seq, state, code? } }` to
the requesting instance. The sequence is a decimal string. Compare request,
operation and sequence before updating UI. To cancel, send
`{ method = "cancel", request = original_request, op = operation_id }` to
`app:desktop`. The operation may complete before cancellation takes effect.

## Host integration

Read `Workspace::desktop_commands()` after loading, then use
`set_desktop(true, &["playback"])` only once the trusted adapter is available.
Check the generation captured in each `Request::Desktop` from
`take_requests()` against `desktop_generation(owner)` in the originating
window before accepting it. Verify authorization separately. Dispatch work
off the UI thread. Deliver the complete progress message with
`reply_desktop(owner, generation, message)` on that workspace. It drops late
answers after a successful reload or remount. Never broadcast a dropped answer.
Preview instances cannot issue desktop requests. No WIT change is needed.

Enable the providers crate's `desktop` feature to use `DesktopHost::player`.
The trusted host supplies a validated Player workspace, one allowed owner,
a synchronous in-memory selection lookup and a worker-only playback callback.
The selection returns a one-shot read closure. A window keeps its own
`DesktopSession` and posts each `Reply` to that exact window's event loop.

A local operation ID covers both snapshot preparation and the subsequent
registry operation. Only the original owner and request can cancel it.
Up to 1,024 distinct requests are retained per mounted owner. Further
requests fail with `busy` until remount so retries cannot play twice.
Keep the host alive across windows to share its single playback slot.
Closing a source window cancels pending reads. Running playback continues.

## Running the paired example

Both host builders accept `.desktop(host)` with their optional `desktop`
feature. The starter also needs `MOONFRAME_DESKTOP_PLAYER` pointing at a
trusted Player app folder. See [Player](../examples/player/README.md)
for the two commands and verification steps. The GPUI adapter sends
replies through the originating window's weak entity. Rune posts through
the main workspace handle. Neither route activates a window. A standalone
host can omit the feature entirely.

## Native drag and drop between apps

A Cabinet window can hand off files through the OS to another process.
GPUI exports standard file URLs on macOS and URI lists on Wayland. Rune
exports file copies on macOS when the user holds Option–Command before
lifting the selection. Rune reserves plain drags and Option for local
operations. Its current Wayland backend has no native file drag events.
Cabinet's **Play with Player** command remains available without dragging.

A row opts in with `carry = { file_drag = true, move_path = path,
directory = isDir }`. Both renderers resolve the configured `file_exchange`
writer and live selection at lift. Only grant this role to a trusted file
manager. An external drag exports the actual paths to the OS. It does
not delete the source or grant a Moonframe mod general filesystem access.
Ordinary `carry` values stay local.

For ordinary imports, `drop = <msg>` still receives `paths`, `x` and `y`.
For a private Player command, opt in at the root of the receiving app.

```lua
ui.column {
    grow = true,
    drop = if app.desktop.features.drop_playback == true
        then { desktop_command = "audio.play-object" } else nil,
    ui.text "Drop a WAV file here",
}
```

The host registers `DesktopHost::with_player_drop(player_main, capture)`
with the absolute source of the trusted Player root. The renderers bind
the visible owner generation and call `DesktopSession::drop_files` only
on release. They never derive authority from a Luau message. The reserved
target accepts no `to` or additional fields. A disabled or malformed target
cannot fall back to a path message or grant access to an image.

The receiver rechecks the source, owner, command and generation. A single
local WAV produces a new operation. A worker opens every component without
following symlinks, checks a regular file, enforces the snapshot limit and
rechecks identity after the read. An OS path first identifies a file at
worker open. It cannot prove which bytes existed before the drop. Only
the bounded snapshot reaches the audio helper. No files open during hover.

The root receives `msg.desktop` with the usual request, operation, sequence,
state and optional error code. Cancel using the same request and operation.
A rejected second drop gets its own failed reply and leaves Stop bound to
the active preview. Player keeps only the current dropped job for cancellation.
Closing Player stops that preview. Closing Cabinet after a completed handoff
has no effect on Player. Each process owns its own playback slot.

This adapter handles local files. Virtual documents and arbitrary Luau
tables have no external representation here. No Wasm imports or WIT changes.

## Wasm capabilities

Hosts with the optional `desktop` feature can also register `desktop.objects`
(`describe`) and `desktop.actions` (`discover`, `invoke`, `status`, `cancel`,
`watch`, `unwatch`) on both GPUI and Rune via
`Moonframe::desktop_capabilities(DesktopCapabilities::new(...))` over the
existing `host-call` WIT import. Each loaded provider instance receives a
private epoch-scoped `DesktopBinding` with opaque aliases, strict 64 KiB JSON
v1 validation (rejecting duplicate keys, unknown fields and unsupported
versions), and host-only `desktop_event` notifications delivered through the
worker queue with forgery and active-epoch checks. Use
`moonframe_provider::desktop` in Rust guests (`examples/desktop-provider`);
see [Desktop objects and actions](wasm-providers.md#desktop-objects-and-actions).


## Application discovery, typed shelf and foreign exports

A host session can pair multiple independent owners and receivers without a
global service or ambient filesystem access:

- **`AppDirectory`** (`moonframe-desktop`) validates `AppDescriptor` records
  against an `AppPolicy` requiring either `AppIdentity::TrustedChild` or an
  exact `AppIdentity::AuthenticatedPackage` digest. Valid reloads swap
  generations atomically; invalid reloads preserve the previous registrations.
  `AppDirectory::choose` returns `Choice::Ambiguous` when two or more eligible
  players match without a saved preference; only the explicitly chosen receiver
  gets a fresh `Grant` from `AppDirectory::offer_to`.
- **`Shelf`** (`moonframe-desktop`) keeps ordered display references only
  (`stage`, `list(cursor, limit)`, `remove`, `revoke`, `resolve`, `relink`).
  Independent owners register via `Shelf::register_owner` and are always asked
  afresh on `resolve` outside the shelf lock. Dropping an owner marks its items
  `offline`; TTL expiry or file replacement marks them `expired` (removable or
  relinkable); revocation marks them `revoked`. Cabinet's local path shelf
  (`examples/cabinet/components/cabinet-shelf.luau`) stays separate and intact.
- **`ExportRegistry`** (`moonframe-desktop`) exports a deliberately chosen
  object into a standard `ExportedPayload` (`audio/wav`, `text/plain` or a
  registered standard `ExportAdapter`) with a sanitized basename and bounded
  bytes for unprivileged foreign consumers — never paths, `ObjectRef`s or grants.
- **`DesktopShelfHost`** (`moonframe-providers::desktop::shelf`, behind the
  `desktop` feature) bridges these contracts to an opted-in native provider and
  converts loaded root declarations via `descriptor_from_workspace`. See
  [examples/desktop-shelf](../examples/desktop-shelf/README.md) and
  `cargo run -p moonframe-desktop --example shared_shelf`. No WIT change.


## Collections from another app

A host can let one app list what another has open, without copying it or
handing over paths. `moonframe-desktop` holds the contract and
[its README](../crates/moonframe-desktop/README.md#collections) the rules.
Cabinet's folder is the first source. It is off until a host installs it:

```rust,ignore
let registry = CollectionRegistry::new();
let folders = FolderCollections::register(&registry, host_id, provider_id)?;
// The `fs` provider, as `with_services` makes it, plus the folder on screen.
let fs = moonframe_fs::with_collections(images, board, services, moves, folders.clone());

// After the person agrees to share the folder on screen:
let client = registry.client();
let scope = folders.current().ok_or(Error::Unavailable)?;
let grant = registry.grant(&client, scope.clone(), CollectionAccess::default())?;
let list = CollectionProvider::new(client, CollectionQuery::all(scope), "picker");
```

`FolderCollections` needs the `desktop` feature of `moonframe-fs` on Unix.
It serves the listing Cabinet has already read: no second scan or watcher.
Leaving the folder ends access. Item IDs survive a rename and a restart. An
atomic save or a new file under an old name gets a new ID. On a volume that
records no creation times, IDs last for one listing and the folder's scope for
one visit: rows still show, but a selection or grant never passes to a
replacement.

`CollectionProvider` (`moonframe_providers::desktop::collection`) is a native
provider that shows the result in the receiving app. Register it under a name
of your choice, here `list`, with one approved owner mod. Keep the grant as
long as the list should work. It sleeps between messages and changes.

```lua
local list = app.list
-- list.state "ready" | "unavailable", list.code, list.total, list.revision
-- list.entries[i] = { id, kind, label, size?, modified? }, nil until loaded
-- list.selected = its row in this snapshot, list.lost = gone or replaced
return state, {
    { to = "provider:list", msg = { show = { first = 1, last = 40, revision = list.revision } } },
    { to = "provider:list", msg = { select = 3, revision = list.revision } },
}
```

Draw a placeholder for a nil row and send `show` when the visible range
changes. It keeps at most four pages of 256 rows. Send `{ select = false }` to
clear and `{ reopen = true }` after `unavailable`. Read `selected` from each
snapshot instead of keeping a row number.

## Local components in Rust hosts

For a trusted, in-process presentation, keep one
`moonframe_desktop::LocalComponent<C>` on the owner worker for each live export.
Use a closed Rust command enum `C: LocalCommand` with a small, ordered, copyable
`Kind` enum. Decode and bound arguments at the host boundary. The host decides
which compiled presentation to load and authenticates its sender. No code,
file handles, grants or executable names need to cross this boundary.

1. Build a `ComponentSpec<Kind>` with distinct command kinds (at most 16),
   size hints and a `StateSchema` with 1–32 distinct field names. Both versions
   must be 1. Pass `new` a vector in field order. Each `LocalValue` is a
   boolean, unsigned integer or nonblank display label of up to 128 UTF-8
   bytes without controls. The initial projection fixes each field's type
   for this export. A type mismatch rejects the entire publication without
   changing the revision or any field. Project only public data.
2. Call `mount` with a host-created `MountBinding::controlled(viewer, kinds)`.
   Use an empty list for read-only. Effective commands are the intersection
   with the descriptor. Each export supports 64 simultaneous mounts.
3. Drain `take_update(&id)?` on mount, after `publish`, after dispatch and
   when revealing a view with `set_visible`. Deliver only `Some(update)` to
   that viewer. Copy the borrowed fields and values before returning to the
   worker loop. Keep the sequence lossless across Luau as a decimal string.
   Hidden mounts receive nothing. On reveal, drain once for the latest
   missed revision. If nothing changed, reuse the retained view state.
   Repeated show requests do not cause extra deliveries. No timer runs.
4. Call `dispatch(&id, sender, version, seq, command, apply)` with the
   authenticated sender and last rendered revision. The callback runs only
   for a visible, authorized, current mount. Admission consumes the revision
   even if the callback fails. Drain fresh revisions for all visible siblings.
   Do backend I/O outside shared locks. Revoke with `revoke(&id)` on close
   or reload. Drop the export on owner loss. Never restore a mount ID.

See [the magnifier tests](../crates/moonframe-desktop/tests/local_component.rs)
for an independent typed command and [Listening Room](../examples/desktop-workbench/README.md)
for a native window controlling one child. The existing `ComponentRegistry`,
transport subscriptions, Luau desktop requests and Wasm interfaces are unchanged.

## Detachable playback controls

A root `main.luau` may also declare up to 16 unique connected component
descriptors under `desktop.components`. Each descriptor carries an ID,
version, title key, bounded size constraints, a public read-only state schema
and the transport commands it accepts (`pause`, `resume`, `seek`, `stop`).

```lua
desktop = {
    commands = { ... },
    components = {
        {
            id = "player.transport",
            version = 1,
            title_key = "player.transport",
            size = { min_width = 280, min_height = 160, default_width = 360, default_height = 180 },
            state_schema = {
                name = "player.transport",
                version = 1,
                fields = { "state", "position", "duration", "sample_rate", "op", "seq" },
            },
            commands = { "pause", "resume", "seek", "stop" },
        },
    },
}
```

When a host opts in with `DesktopHost::with_controlled_play` (and the
`--desktop-player-transport-peer` helper using `transport::serve_controlled`),
`app.desktop.features.transport` is true. Existing `serve` and `Peer::play`
callers remain unchanged. While playback is paused, both parent and child
block on the private Unix socket pair with zero idle polling.

The host exports `player.transport` bound to the single active preview session
and mounts the initiating owner automatically. A view receives read-only state
privately as `{ desktop = { transport = { mount, op, order, seq, version, state,
position, duration, sample_rate, commands, code? } } }`. The bundled
`player-transport` component renders the same presentation in Player, in a
detached mod window (`transport`), and inline in Cabinet. Unknown versions
render a safe unavailable view without interactive controls.

Compare the decimal string `order` across replies to a view, even across
remounts. Discard older replies. The snapshot `seq` can stay unchanged when
detaching a paused player, so it only orders snapshots within a mount.

- `mount`: `{ method = "mount", component = "player.transport", op = op, target = "transport", read_only = false }`.
  Only the initiating owner can mount controls for itself or the installed
  `transport` view, with a user gesture. A viewer cannot upgrade a read-only
  mount. If playback ends or access is revoked while hidden, Show delivers
  the final outcome once.
- `control`: `{ method = "control", mount = mount, command = "pause" | "resume" | "stop" }`
  or `{ method = "control", mount = mount, command = "seek", frame = n }`.
  Requires a user gesture, active mount ownership and host command allowance.
  Dispatched off the UI thread; the resulting state fans out to all visible views.
- `visibility`: `{ method = "visibility", mount = mount, visible = false | true }`.
  Hidden mounts receive zero updates and produce zero redraws; unhiding
  delivers one coalesced latest snapshot.
- `unmount`: `{ method = "unmount", mount = mount }`. Closing a detached mod
  window also calls `DesktopSession::unmount_owner` automatically on GPUI and
  Rune. Unmounting or revoking one mount leaves sibling views and audio
  playback running. Disconnecting marks views `unknown` without replay, and
  reconnecting after restart requires a fresh mount against the new session.


## Documents and sessions

`moonframe_providers::desktop::session` (behind the `desktop` feature) keeps
one window's session and its documents for one mod. It is a native provider,
so an app without it is unchanged and keeps nothing.

```rust
let host = DesktopSessionHost::new(SessionFile::new(path, policy))
    .with_object(EntryId::new("note")?, note_reference)
    .with_documents(origin, notes_provider, documents)
    .with_source(origin, audio_provider, recordings)   // a SessionSource
    .with_save_target(pick_a_copy);                    // such as a save panel
app.native("desktop_session", move || host.provider("shell"))
```

The host chooses the file, the owners, the policy and the mod. Luau names
entries by ID and never an object, path or provider. `app.desktop_session` is
`{ available, epoch, problem? }`. Everything else is a private reply,
`{ desktop_session = { request, action, ok, code?, ... } }`:

| `action` | Sends | Reply |
| --- | --- | --- |
| `restore` | nothing | `views` by ID (`component`, `version`, `status`, `document`, `anchors`, `selected`, `state`) and `documents` by ID (`status`, `state`, `edit`) |
| `checkpoint` | `views` by ID, the same fields without `status` | `revision` |
| `authorize` | `document` | its new `status`, after the person asked |
| `open` | `document` | `state`, `edit`, `text`, `gone` |
| `edit` | `document`, `edit` (the count it follows), `text` | the new `edit` |
| `save`, `save_as`, `refresh`, `keep_mine`, `take_theirs` | `document` | `state`, `edit`, and `text` when it changed |

Ask for `restore` when `epoch` changes, before the first `checkpoint`. Both
`edit` values are decimal strings. A `status` is `ready`, `changed`, `missing`,
`denied`, `offline` or `unsupported`. Show anything but the first two as a
placeholder and offer `authorize`. A checkpoint is refused with `conflict` when
another window changed that view, or which document it shows, until the mod
restores again. Restoring reads the file again: a document another window
replaced is closed here, with unsaved edits left in its draft. The first
window to ask owns the session, and others get `busy`. Text is kept as a
private draft at the provider's `interval` while someone types, and it ticks at
no other time.

A restored player shows its position, paused. No request in this table starts
playback. [Cabinet](../examples/cabinet/mods/tabs/main.luau) keeps its tabs the
same way: the session has a random key for each tab, and the folder behind a
key stays in Cabinet's own saved state.

The main window's place is still kept by the host itself in `window.json`.
`DesktopSessionHost::with_place` receives the placements of other views.
Run the [Desktop Session example](../examples/desktop-session/README.md) to try
both. No WIT or Luau type changes.

## Reviewed layout edits and undo

A trusted host can change a running component's layout after a review, and undo
it later without touching playback or text. `moonframe_providers::desktop::review`
(feature `desktop`) has the two halves. `LayoutReview::connect` returns a
`WindowAgent` to install on that window and a handle for a worker.

1. `explain(owner)` describes a view listed in the `ReviewScope`, without source
   or private values. A session opened with `ReviewAccess::Explain` stops here:
   previews are denied on the window thread.
2. `preview(&explanation, edit)` runs the trusted candidate in isolation and
   hands inert views to the host's `Present` callback. The scope's `check` must
   accept each consumer's old and new trees. Every consumer needs a grant.
3. `approve(ticket)` publishes after the person agrees. It is `Stale` if a view
   changed or another preview replaced this one, and `Conflict` if the file did.
4. The host's `Reload` callback reloads the window. `Published::verified` tells
   whether every consumer then drew the new source.
5. Record `Published::change` in an `UndoHistory` of kind `Layout`. Undo and
   redo run the same review, scope checks and publisher on the current views.

Views keep their state across the reload only if `init` returns the `previous`
it gets. The publisher accepts only projects in the system's
temporary folder. Elsewhere `approve` is `Denied` and writes nothing.
Receipts last for the session, and no Luau or WIT interface changes.

This runs the whole sequence in a temporary folder, without opening a window:

```sh
cargo run -p moonframe-providers --features desktop --example desktop_undo
```
