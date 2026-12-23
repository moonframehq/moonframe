# Track 17 · Personal UI overrides

A trusted host can persist a reviewed choice without writing Luau or
restoring mod state. The headless example uses the shipped Layout picker,
its tabs component and stylesheet. It changes the gap on the
`looks.layout` row with ID `joined` from the 10 px rule to `Space::Large`.

## Host API

1. Construct `moonframe_store::personal::Profile::new(paths::state_dir(), config.app_id())`
   with the launcher's trusted, profile-qualified ID. Skip this for a
   session without user data. Call `profile.load(done)`. All callbacks
   run on a worker. Post each successful snapshot to the owning workspace
   thread and call `snapshot.install(&mut ws)`. The first install binds the
   profile. Keep the snapshot and invalidate only visible returned owners.
2. After a fresh pick and grant, form a `moonframe_core::personal::Key`
   from the base mod owner, `SemanticAction { action, id }` and property.
   Read `ws.personal_baseline(&key)` before review. Track 16 can map explicit
   label weight to `Property::LabelWeight` and `Value::Weight`, and explicit
   padding to `Property::Padding` and `Value::Padding`. Gap accepts a
   `Value::Gap` token or a whole-pixel `Value::StyleGap` baseline, with a
   gap token as the desired value.
3. Recheck the grant and picked revision on approval. Submit
   `snapshot.set(&ws, Change { key, expected, desired }, done)`. Rejecting
   needs no call. Handle immediate validation or worker-launch errors and
   asynchronous storage errors separately. Install the successful result
   as in step 1. On stale storage, reload and review again.
4. List `snapshot.changes()` and query `ws.personal_status(&key)`.
   A changed value, missing owner or control, ambiguity or unsupported shape
   leaves that property alone. Review a new expected value to keep the
   preference, or call `snapshot.reset(&key, done)` and install the result
   to follow upstream. Missing and ambiguous records can be removed or left
   to match again when the unique target returns.

## Boundaries

The existing source layers load normally. A checked draw of an opted-in
owner scans its own stacks and panels once for the requested identities.
Cache hits do no override work. Snapshot installation changes only typed
node fields and revisions. No view evaluation, polling or file I/O runs
during installation. The private, versioned JSON document under
`personal-ui/` is capped at 64 KiB and 64 changes. A worker locks per app,
compares the prior snapshot and atomically replaces the file. Unix uses
0700/0600 permissions and syncs the state root and the containing directory
before acknowledging a save or reset. If the final sync fails, reload before
retrying because the replacement may already be visible. Windows relies on
the private state root's ACL and has no directory sync in this implementation.
The root and its ancestors must be trusted. There is no cross-window watcher.

Only plain base mods and semantic stacks qualify. Weight requires one
direct text child. Instances, lists, splits, popovers, overlays and image
overlays are outside this first pass. A temporary in-memory VM exchange
is refused for an owner with saved overrides. Normal source reload works.
Identity reuse with the same baseline cannot be distinguished from continuity.
This is opt-in Rust API and headless coverage. The inspector, approval bridge,
host event wiring and native presentation are separate integration work.

## Reproduce

Run from the checkout with the shared debug build settings. Tests create
temporary profiles and project copies. The ignored benchmark alternates
the same update and draw with zero and two overrides in one process.

```sh
cargo test --locked --offline -p moonframe-core --lib workspace::personal::
cargo test --locked --offline -p moonframe-store --lib personal::
cargo test --locked --offline -p moonframe-core --lib personal_draw_cost -- --ignored --nocapture
```
