# Scoped desktop search

Use `moonframe_desktop::DesktopSearch` on a trusted worker for one audience.
It starts empty. The host chooses each installation, approved command, staged
object and collection window that audience may see. There is no filesystem
crawl, registry enumeration, saved index, process launch or implicit grant.
Search results contain display metadata and session-local identifiers. Keep
the runtime, clients, grants and search scope out of renderer and guest state.

## Host flow

```rust
use moonframe_desktop::{
    AppId, CollectionClient, CollectionHandle, DesktopRuntime, DesktopSearch,
    Error, SearchEntry, SearchId, ShelfItem,
};

fn launcher(
    runtime: &DesktopRuntime,
    app: &AppId,
    clip: &ShelfItem,
    client: &CollectionClient,
    handle: &CollectionHandle,
    text: &str,
) -> Result<(DesktopSearch, Vec<SearchEntry<SearchId>>), Error> {
    let mut search = DesktopSearch::new(runtime);
    search.add_application(runtime, app)?;
    search.add_object(runtime, clip)?;
    search.add_collection(client, handle, 0)?;
    let hits = search.query(runtime, text, 16)?;
    Ok((search, hits))
}
```

Keep the scope on the worker across keystrokes. For commands use
`search.add_command(runtime, recipient, target, Some(clip))` with an
already approved runtime shelf offer. Use `None` for a granted command with
no selection. Search never calls the handler, opens the object or consumes
the grant. Do not mint grants to populate a launcher. Host actions available
before approval can use the projection below.

Each hit has a typed `id`, `kind`, `label` and `source`. The source is a
display hint. Always use the whole ID for selection and equality.

| SearchId variant | Label and source | What binds the row |
| --- | --- | --- |
| Application | Installation title and app ID | Runtime session and admitted app ID. Stopped apps remain launchable. Root-backed manifests are verified again. |
| Command | Command title key and receiver instance | Exact command reference including generation, optional shelf item and unique grant lifetime. Only enabled, unused offers for one recipient from this runtime qualify. |
| Object | Staged label and provider | Shelf ID, full object reference including revision, shelf version and owner generation. Owner resolution must confirm the reference. |
| Collection | Item label and collection ID | Origin, provider, collection, caller-bound handle, item ID and page revision. A new revision requires a fresh result even after a move. |

The host pairs the command and collection clients for the same audience.
The scope rejects mixing recipients within either service and keeps only
weak connections. Keep the intended clients and grants alive separately.
Rebuild the scope when policy or audience changes, or to admit replacements.

### Collections

Supply an open handle with `CollectionAccess.search`. Even an empty search
requires that permission. Hidden access, sort and provider filtering remain
those of the original projection. A window covers at most
`MAX_COLLECTION_PAGE` (256) rows from the supplied zero-based start. Ranking
applies within the supplied windows and explicit rows. To find matches deep
in a large collection, set `CollectionQuery.text` before opening the handle
and rank the provider's matching page. Close obsolete handles through the
original client. Search neither opens nor closes them.

A worker reads the current revision, pages at exactly that revision and
checks it again after materialization and before returning. A retained
`CollectionView` may still display an old snapshot and cannot establish
freshness. Failed refreshes, duplicate IDs in a page and invalidated windows
contribute no rows. Invalid display labels are skipped. The owner must
publish immutable snapshots, report changes or gaps through the lease and
implement unambiguous identity lookup. Silent external changes require
verification by the owner at the actual operation.

### Revocation and activation

1. Subscribe to shelf and directory changes, collection watches and the
   host's grant, session and policy lifecycle. Account for the next shelf
   expiry. Clear affected rows immediately. Discard late responses using
   a host query generation and refresh only while visible.
2. On activation call `search.recheck(runtime, &shown)` with the original
   row. On error clear it and refresh. Never substitute another hit at the
   same position or with the same name. A collection recheck seeks the exact
   item at the shown revision, verifies the window and rereads that row.
   Shelf relink and owner replacement invalidate even identical metadata.
   Dropping and reissuing an identical command grant changes its ID.
3. Use the ordinary checked operation for the user's explicit choice.
   For example, keep the original shelf item and chosen candidate for
   `DesktopRuntime::offer_checked`, or invoke an existing approved command
   through the same client with its exact target and selection. Recheck
   cannot reserve authority across a race. The operation must still enforce
   its own policy and identity checks.

Results are snapshots. A stale source can leave a short page while unrelated
hits remain usable. An invalid query, closed runtime or foreign runtime
returns an error. Search has no background tasks or polling.

## Host-supplied launcher rows

`search_projection(&entries, text, limit)` ranks a slice of
`SearchEntry<K>` and returns borrowed rows. Use a unique `K: Ord`, such as a
host enum carrying the exact app, command or object identity and generation.
Provide localized labels and provenance the audience may already see.
Rebuild from current host state on change and verify the exact row and action
again before dispatch. This pure function has no live authority checks.
Duplicate keys fail with `Conflict`. Invalid labels or sources fail with
`Invalid`. Keep private paths, credentials and capability values out of all
display fields and keys.

## Ranking and cost

Both paths trim the query and compare Unicode lowercase text. Exact label,
prefix, word boundary and substring matches rank in that order, followed
by the same tiers for source matches. Empty text matches every row. Ties
preserve projection order. Worker ties follow typed ID order for explicit
rows, then handle order and provider page order.

- Query text is at most 256 UTF-8 bytes. Labels and sources are nonblank
  and at most 128 bytes. Control characters are invalid.
- Request 1 through `MAX_SEARCH_RESULTS` (64) hits. Each scope or projection
  has at most `MAX_SEARCH_ENTRIES` (1,024) candidates. A collection window
  reserves 256 slots even when empty. Excess input fails with `TooLarge`.
- With bounded fields, ranking and uniqueness checks take at most
  O(n log n) CPU and O(n) temporary space. The worker verifies matching
  candidates in order until the limit fills or candidates run out. Dead
  rows can require checking every candidate. Each collection contributes
  one bounded page. A selected collection hit needs one seek and a one-row
  read. Provider refresh, identity lookup, manifest I/O and owner callbacks
  have provider-dependent cost. Keep them off the render thread.

Run the CPU benchmark with
`cargo test --offline --release -p moonframe-desktop --test search_bench -- --ignored --nocapture`.
One Apple Silicon run with 1,000 iterations per case measured the following
times in microseconds. All owners were in memory. These timings exclude
real provider latency, rendering and presentation.

| Operation | First | p50 | p95 | p99 |
| --- | ---: | ---: | ---: | ---: |
| 1,024 projected rows, top 16 | 220 | 122 | 126 | 138 |
| 256 staged objects, resolve top 16 | 49 | 26.5 | 29.3 | 30.5 |
| Recheck one staged object | 1.5 | 0.75 | 0.88 | 0.92 |
