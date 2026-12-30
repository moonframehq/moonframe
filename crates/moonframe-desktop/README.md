# Desktop command contracts

A host owns one `Registry` and creates one `Client` per authenticated connection.
Give the connection only its client. Run discovery, admission and all blocking
reads on workers. The registry runs no background tasks or polling timers.

The following worker example uses an in-memory payload and a test sink.

```rust
use moonframe_desktop::*;
use std::{io::Read, sync::Arc};

struct Sink;

impl CommandHandler for Sink {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        input.open()?.read_to_end(&mut bytes).map_err(|_| Error::Denied)?;
        assert_eq!(bytes, [1, 2, 3]);
        reporter.running();
        reporter.complete();
        Ok(())
    }
}

# fn main() -> Result<(), Error> {
let registry = Registry::new();
let client = registry.client();
let player = registry.register("player", CommandSpec::play_wav(), Arc::new(Sink))?;
let selection = ObjectRef::wav("cabinet", "fs", "42")?;
let source = BytesSource::wav("Pacific.wav", vec![1, 2, 3])?;
let _grant = registry.offer(&client, &player, selection.clone(), Arc::new(source))?;
let call = Invocation {
    request: RequestId::random(),
    target: player.target(),
    object: Some(selection),
};
let id = client.invoke(call.clone())?;
assert_eq!(client.invoke(call)?, id);
assert_eq!(client.watch(id, 0)?.recv()?.state, State::Completed);
# Ok(())
# }
```

- Use `discover(&object)` for the selected revision. With no selection, use
  `discover_empty()` for the caller's approved `InputSpec::None` commands.
  Each requires a separate `offer_empty` grant and runs with `object: None`.
- A reference carries identity only. The trusted host checks intent, recipient
  and selection before offering a source. Keep the grant through transfer.
  Admission consumes that approval. A single read must begin within 30 seconds.
  Dropping the grant revokes subsequent reads, including on an open reader.
- Keep the registration for the app or document lifetime, even while the
  palette is closed. Dropping it invalidates old targets and marks unresolved
  operations unknown. Only the original reporter can reconcile the outcome.
- Keep a reporter while working asynchronously. Signal running only after the
  backend accepts the work. Cancellation stays pending until acknowledged.
  A subscription reads the latest snapshot and may skip intermediate progress.
  After `Unknown`, existing and resumed subscriptions can still receive a
  confirmed outcome while a reporter exists. Dropping the last reporter leaves
  unfinished work `Unknown`, even if a reader or unopened input is retained.
  After the last snapshot, `recv` and `try_recv` return `Unavailable` once no
  further updates are possible. Dropping a subscription leaves playback alone.
- An epoch retains up to 1,024 normalized requests. An identical retry returns
  the same operation, and changing its input returns conflict. When full, drain
  work and create a new connection. Losing the epoch ends deduplication.
- Never serialize clients, grants or permits. IDs and decimal counters can be
  serialized. They convey no authority. The crate does not install a host
  adapter, launch a helper or extend Luau or WIT on its own.

## Opt-in desktop runtime

Create one `DesktopRuntime` on a trusted worker per signed-in user session.
Ordinary apps opt in by constructing it. Nothing scans the machine, polls for
changes, launches programs or reads `MOONFRAME_DESKTOP_PLAYER`. The host
authenticates each receiver and binds compiled handlers or a paired child.
Only the host can supply identity, policy, installation roots and owner code.
A package digest must be verified independently before using
`AppIdentity::AuthenticatedPackage`. A manifest cannot establish identity.

```rust,no_run
use moonframe_desktop::*;
use std::{collections::BTreeMap, path::Path, sync::Arc};

fn session(
    player_root: &Path,
    paired_player: Arc<dyn CommandHandler>,
    cabinet: Arc<dyn ShelfOwner>,
    selection: ObjectRef,
) -> Result<(), Error> {
    let play = CommandSpec::play_wav();
    let policy = AppPolicy::trusted_children()
        .allow_command(play.id.clone())
        .allow_representation("audio/wav")?;
    let mut desktop = DesktopRuntime::new(policy);
    let expected = AppDescriptor {
        app: AppId::new("player")?,
        title: "Player".into(),
        commands: vec![play.clone()],
    };
    desktop.install_root(AppIdentity::TrustedChild, player_root, &expected)?;
    let player = desktop.start(&expected.app, BTreeMap::from([(play.id.clone(), paired_player)]))?;
    desktop.register_owner(selection.origin.clone(), selection.provider.clone(), cabinet)?;
    let item = desktop.shelf().stage(selection, Description::wav("Clip"), None)?;
    let Choice::Single(receiver) = desktop.choose(&item.id, &play.id)? else {
        // A full host presents alternatives or reports an unavailable receiver.
        return Ok(());
    };

    // After explicit user approval of this item and receiver.
    let client = desktop.registry().client();
    let grant = desktop.offer_checked(&client, &item, &receiver)?;
    let op = client.invoke(Invocation {
        request: RequestId::random(),
        target: receiver.offer.target,
        object: Some(item.object),
    })?;
    let mut changes = client.watch(op, 0)?;
    while !changes.recv()?.state.is_terminal() {}
    drop(grant);
    desktop.stop(&player)?;
    desktop.shutdown();
    Ok(())
}
```

For each configured absolute app directory, `install_root` reads only
`desktop.json` (regular file, at most 64 KiB). Its JSON must deserialize to the
independently pinned `AppDescriptor`. Generate it at packaging time with
`serde_json::to_vec_pretty(&expected)`. Configure trusted parent directories
and keep the app directory and file free of symlinks. Report or skip failed
entries independently. For a bundled descriptor, call
`install(AppIdentity::TrustedChild, expected.clone())` instead.
`installed()` returns admitted declarations, including stopped receivers.
Only started instances appear in `choose`. For `Choice::Ambiguous`, show the
candidates and retain the selected row. A saved preference may yield
`Choice::Preferred`. Neither grants access.

Keep the session on a worker and send display metadata to the UI. Subscribe
to `directory().on_change` and `shelf().on_change` for updates. Keep callbacks
short and enqueue work. Run slow invocation and subscription waits on separate
workers so exit handling remains responsive. Keep the client and grant alive
through transfer. A shown row goes to `offer_checked`, while `offer` resolves
the current row by ID. Recheck source permissions and content in the owner.
Never expose the registry, directory, shelf or runtime to an untrusted mod.

On reload, provide fresh handlers for the same pinned commands. The runtime
checks disk manifests again at start and reload. A failed pin check during
reload stops that instance. A valid reload rotates command targets and revokes
old grants. Forward child exit or disconnect to `stop` with its instance ID,
and source exit to `unregister_owner`. The host owns process cleanup. Shutdown
or drop releases runtime-owned registrations even with cloned host adapters.
Use a new session for a different user or trust policy.

Run `cargo test --release -p moonframe-desktop --test runtime -- --ignored --nocapture`
to compare direct calls with the runtime on eight receivers and a small
in-memory transfer. This measures elapsed worker time without IPC,
audio decoding or presentation.

## Application discovery, typed shelf and foreign exports

- `AppDirectory` wraps a host `Registry` with an `AppPolicy` admitting
  `AppIdentity::TrustedChild` or exact `AppIdentity::AuthenticatedPackage`
  records (never a raw socket path, process name or Unix UID). `AppLease::reload`
  validates every command and handler before swapping generations, keeping the
  previous registrations intact on error.
- `AppDirectory::choose` sorts equal titles by stable ID and returns
  `Choice::Ambiguous` when two or more eligible receivers match without a saved
  preference. Mint a fresh recipient-bound `Grant` strictly for the chosen
  receiver via `AppDirectory::offer_to`; never infer a receiver from window focus.
  Resolve durable `Shortcut` values against live instances on use.
- `Shelf` stores ordered display references only (`stage`, `list`, `remove`,
  `revoke`, `resolve`, `relink`), never paths, bytes or stored permits. Each
  independent source registers a `ShelfOwner` under its `(HostId, ProviderId)`
  `OwnerLease`. Dropping the lease marks staged items `Offline`; TTL expiry or
  owner staleness marks them `Expired` (removable or relinkable); explicit
  revocation marks them `Revoked`. `resolve` releases the shelf lock before
  asking the owner again.
- `ExportRegistry` converts a freshly resolved object into a standard
  `ExportedPayload` (`media_type`, sanitized basename and bounded bytes) for
  unprivileged foreign consumers via `WavExportAdapter`, `PlainTextExportAdapter`
  or custom `ExportAdapter`s. `export_from_shelf` re-validates through the shelf
  and fails closed on offline, expired or revoked entries.

## Collections

A `CollectionRegistry` lets one app page through another's live collection.

```rust,no_run
use moonframe_desktop::*;

# fn source() -> std::sync::Arc<dyn CollectionSource> { unimplemented!() }
# fn main() -> Result<(), Error> {
let registry = CollectionRegistry::new();
let lease = registry.register(HostId::new("host")?, ProviderId::new("files")?, source())?;
let scope = lease.scope(CollectionId::new("folder-1")?);
let client = registry.client();
// Only after the person agreed to share this exact collection.
let _grant = registry.grant(&client, scope.clone(), CollectionAccess::default())?;

// On a worker of the granted caller:
let opened = client.open(CollectionQuery::all(scope.clone()))?;
let page = client.page(&opened.handle, opened.revision, 0, MAX_COLLECTION_PAGE)?;
if let Some(item) = page.items.first() {
    let anchor = CollectionAnchor::new(scope, item.id.clone(), 0);
    let event = client.watch(&opened.handle, opened.revision)?.recv()?;
    match client.seek(&opened.handle, event.revision, &anchor)? {
        Some(offset) => println!("the same object is now at {offset}"),
        None => println!("gone or replaced: select nothing"),
    }
}
client.close(&opened.handle)?;
# Ok(())
# }
```

- A scope, handle, query and anchor name things. Only a `CollectionGrant` held
  by the host authorizes one client for one scope. Searching and hidden items
  need `CollectionAccess` of their own. Dropping the grant ends its handles.
- `page` takes 1 to 256 items at an exact revision. A reported change makes
  that revision `Stale` at once, so a row number never means another object.
  A start beyond the total is `Invalid`. Equal to the total is an empty page.
- `CollectionEvent` carries no rows. After each one, page again and `seek`.
  Events coalesce, and `gap` admits that revisions were skipped or that the
  owner lost notifications. A change the query does not show makes no event.
- A handle that was closed, revoked or lost its owner is `Stale`. Open again:
  `Denied` or `Unavailable` says why it cannot. An owner that fails for now
  serves no old rows, and a waiting watch reports the recovery.
- `CollectionAnchor` is the only collection value meant to be persisted. It
  holds an opaque item ID and a scroll hint, and needs a new grant to resolve.
  Never select whatever now stands at its `offset`.
- To read several pages and a seek that agree, use `client.latest(&handle)`.
  Its `CollectionView` holds one revision still, so it needs no retry however
  often the owner reports changes. It ends with its handle.
- An object the owner cannot tell from a later replacement gets an ID that is
  good for one snapshot only. Show it, but expect `seek` to lose it.
- Build items in `CollectionSnapshot::item`, not when opening. `find` must
  return `None` for a replaced or ambiguous object.

## Connected components and transport subscriptions

- `ComponentRegistry::export` binds a validated `ComponentSpec` (ID, version,
  bounded `SizeConstraints`, public read-only `StateSchema` and allowed
  `TransportCommandKind`s) to one active `OperationId` and `TransportController`.
  Dropping the `ComponentExport` lease revokes all mounts without replaying audio.
- `ComponentRegistry::mount` attaches a viewer under an explicit `MountBinding`
  whose allowed commands are intersected with the export's spec (empty for a
  read-only mount). Unknown component versions mount as a safe read-only
  `Unavailable(Unsupported)` view with zero allowed commands.
- `MountedComponent::send` rejects terminal and `Unknown` exports before calling
  the controller, rejects mismatched-`op` controller replies with `Invalid`, and
  never allows a stale reply to overwrite a newer seek or terminal state.
- `TransportSubscription` coalesces updates to the latest snapshot, delivers
  zero wakeups while hidden (`set_visible(false)`), delivers one coalesced
  snapshot on unhide, and wakes blocked hidden or incompatible subscribers
  immediately with `Unavailable` on revoke, disconnect, drop, or terminal state.
- On Unix, `transport::serve_controlled` and `Peer::play_controlled` opt into
  interactive pause, resume, seek and status frames over the same private socket
  pair while keeping `transport::serve` and `Peer::play` unchanged. While
  paused, both peers block on socket `read()` with zero idle polling.

## Documents and session recovery

`Documents` gives one owner `create`, `open`, `recover`, `save`, `save_as`,
`refresh`, `resolve` and `close` over a `DocumentStore`. `FileDocuments` is the
store for ordinary files: the host binds each opaque ID to a path.

```rust
use moonframe_desktop::*;
use std::sync::Arc;

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let dir = tempfile::tempdir()?;
# #[cfg(unix)]
# std::fs::set_permissions(dir.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
# let path = dir.path().join("note.md");
# std::fs::write(&path, "before")?;
let mut object = ObjectRef::wav("app", "notes", "1")?;
object.kind = Kind::text();
let files = Arc::new(FileDocuments::new());
files.bind(object.id.clone(), &path);
let drafts = Arc::new(FileDrafts::open(dir.path().join("drafts"))?);
let notes = Documents::new(
    object.origin.clone(), object.provider.clone(), Kind::text(), files, Some(drafts),
);
let note = notes.open(&object)?;
note.edit(note.snapshot().edit, b"after".to_vec())?;
let saved = note.save(note.snapshot().saved.as_ref())?;
assert_eq!(saved.state, DocumentState::Clean);
# Ok(())
# }
```

- Two revisions stay apart. `saved` names the stored content and is what `save`
  expects. `edit` counts changes to the draft and is what `edit` expects. An
  undo is an `edit` at the count its receipt recorded. Saving leaves it alone.
- Typing during a save stays and leaves the document dirty. When the store
  moved on, a save returns `Conflict`, writes nothing and keeps the draft.
  `resolve` takes the external revision the person saw. `save_as` keeps both
  versions and never replaces a file.
- Call `keep_draft` after a pause in typing. At launch, `recover` an ID before
  `open`, which refuses to go past a waiting draft. `suspend` closes a document
  and leaves its draft.
- Drafts hold private text. `FileDrafts` makes a folder only this user can read.
  It returns `Denied` for one that is a link, is another user's or can be
  changed by others, or is in a folder where others can rename it.
  `private_folder` is the same check for a host's own files.
- `FileDocuments` compares bytes, so a rewrite that keeps the size and time is
  noticed, after a restart too: a draft privately holds the text it began from.
  An editor saving at the same moment keeps its file. If two did, the newest
  stays and the other is kept beside it as `.moonframe-<id>.kept`. Our own
  saves take turns, across processes on Unix. A program still writing into the
  replaced file through an open handle is not seen.

`SessionFile` keeps a `Checkpoint`: providers, document references, views and
placements. There is no field for a path, label, content, grant, operation,
mount or receipt. `SessionPolicy` allows nothing until the host names each
provider and `ViewSchema`.

- `save(expected, checkpoint)` compares and swaps under a lock. After
  `Conflict`, load again and add to what the other window kept.
- `migrate` reads this version and the host's older `window.json`. A newer or
  damaged file is refused and never written over. `set_aside` moves it away.
- `RestoredSession::restore` asks the `RestoreHost` for providers, documents,
  views, then placements. A missing, denied or offline document leaves its view
  in the layout as a placeholder. `authorize` asks again for one document once
  the person chose it. Nothing plays, opens a prompt or takes focus by itself.
- A view keeps opaque `anchors`. Their owner resolves them. One it no longer knows is dropped, never guessed.

Try it with `cargo run -p moonframe-desktop --example session_restore`.

### Restoring several applications

Run `cargo run -p moonframe-desktop --example app_sessions`. One process
saves Notes and Player, including a private draft and a paused position.
A new process restores them with the external display gone. Both start with
access denied. The demo simulates two Allow clicks and checks the recovered
draft and zero command dispatches. It uses local files and runtime registrations
with a headless window adapter.

On the trusted worker, create `AppSessions::default()`. For each app:

1. Choose one running instance explicitly. Call
   `bind(&runtime, app, identity, instance, file, adapter)` with the expected
   `AppId` and `AppIdentity` from trusted configuration, the `InstanceId` from
   `DesktopRuntime::start`, and its own `SessionFile` and `RestoreHost`.
   Keep a stable private path per user and verified app. Never alias paths or
   assign a previous owner's file to a replacement. The host owns that mapping.
   Each file is an ordinary checkpoint with its own policy, revision and ID
   namespace. There is no group manifest or transaction.
2. Call `restore(&runtime, &displays)` once for the group. Check each result
   independently. A new file starts at revision zero. A failed load can be
   retried without redisplaying successful peers. The runtime must still have
   the bound instance and generation. On exit or reload, discard pending UI
   actions, `unbind(&app)` and pair a fresh adapter before restoring it again.
3. Inspect `session(&runtime, &app)` for view and document availability.
   Keep the exact `DocumentEntry` shown with an Allow button. Only on that
   action call `authorize(&runtime, &app, &shown)`. The adapter must independently
   verify current access and object identity. A reference or saved selection
   never grants access. Show changed revisions for review and leave playback
   paused until a separate explicit Play.
4. At shutdown, before stopping each app, call
   `save(&runtime, &app, expected_revision, checkpoint)`. A successful save
   ends that restore. A conflict leaves it intact. Reconcile concurrent changes
   using the file's current checkpoint before retrying.

Supply `SessionDisplay` bounds and work areas in desktop logical pixels,
primary first. `Placement::fit` prefers the same display, then the greatest
overlap, then the first usable display. It fits the frame inside the work
area and leaves the stored placement alone. Window frames follow the native
window file convention, screen-relative on macOS and desktop-relative
elsewhere. Without displays, views restore at their default positions.
Queue placement on the UI thread without raising or focusing windows. Defer
fullscreen if the platform would activate the window.

### Restoring a collection selection

A host can put a `CollectionAnchor` in `ViewEntry.position`. Enable
`ViewSchema::anchors()` and allow the origin and provider in `SessionPolicy`.
Keep the collection handle, search text and file grant out of the checkpoint.
On restore, the host must obtain fresh access and open a new listing. Call
`view.seek_selection(&client, &listing)` in the owner's worker. A returned
offset belongs to that revision only. Reopen on a stale revision, and leave
the selection empty on `Ok(None)`. The old offset is only a scroll hint.
The Cabinet tabs demo uses the separate ordered tab keys and active key.

## Undo receipts

- `UndoHistory` keeps the undo and redo of one target for one owner. Give each
  document, layout and player its own, with a `HistoryKind` and an `UndoTarget`
  that returns its revision. A seek or new typing then leaves a layout receipt
  valid, and undoing the layout leaves both alone.
- `record` takes a completed `Snapshot` and a `Change` whose `after` is still
  current. It refuses unfinished work with `Invalid` and an `InverseEffect` of
  `Overwrite`, `Delete` or `External` with `Unsupported`. Offer no Undo then.
  It answers `Stale` if another change, undo or `boundary` finished while it
  asked for the revision, so a late call never displaces newer receipts.
- Callbacks run without the history's lock, including an inverse's destructor.
  They may call the history, which answers `Busy` during an undo.
- `check` asks whether a receipt would apply. `undo` takes the revision the
  caller last saw, checks every item again, and calls `Inverse::apply`, which
  compares the revision under the owner's own lock. A refusal changes nothing
  and keeps the receipt.
- An undo that ran returns `inverse`, the redo. With `failures` it ran in part:
  show each one, and offer `remaining` to retry only those items.
- Receipts name an inverse and carry no authority of their own. Another
  history answers `Denied`, even under the same owner name. They cannot be
  serialized, and end with the history, at a `boundary` or after 32 newer ones.
- `moonframe_fs::undo::Relocation` (feature `desktop`) is the inverse of a batch
  of moves or renames. It compares each item's identity and folders and never
  replaces an existing entry. Deleted and overwritten files have no inverse.
- `moonframe_providers::desktop::review` (feature `desktop`) reviews, publishes
  and undoes a component's layout. See [Desktop commands](../../docs/desktop-commands.md).
