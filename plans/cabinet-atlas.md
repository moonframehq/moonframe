# Infinite Cabinet and Living Lenses

Design and execution plan · baseline `0445a0e6` · **proposal, not a shipped feature**. [Interactive study and five boards](../design/cabinet/atlas/README.md) · [earlier roadmap](cabinet-next.md) · [current app](../apps/cabinet/README.md) · [thumbnail measurements](../scripts/thumbbench/README.md).

**First cut — [replay and measurements](../scripts/atlasbench/README.md):** `just atlasbench` shares the prototype fixture with native identity and camera tests. List and thumbnail demand now share one typed, revision-checked projection. The camera remains a test model; these results do not cover GPU uploads or displayed pixels. Next: connect a one-folder viewport to the host and run the pixel-sink experiment independently.

## Product contract

Build the file manager Apple would build starting today. The test isn't how many tools fit in a toolbar. Can someone find a print by appearance, see when it was made, discover how much space it occupies and return to its siblings **without losing it or learning another interface**?

One collection, one selection, one navigation history. A lens answers a question about the collection; it does not change its membership, move a file, rescan disk or silently broaden access. A filter changes membership. A scope change changes where we are looking. A zoom changes how much we can see. Teach those differences through behavior, not onboarding.

Keep conventional List, Icons, Columns, Gallery, path entry, keyboard shortcuts, native Open and the transfer shelf. Atlas is an optional new surface, not the default until measured. An exact path and a rename must remain cheaper than entering a spatial workspace. A machine with indexing, AI and animation disabled has a complete file browser.

## Read the boards as one sequence

| State | Behavior to implement | What is intentionally fake today |
| --- | --- | --- |
| [Atlas](../design/cabinet/atlas/Atlas.webp) | Folder islands, stable positions, pinch at the pointer, drag background, pan across adjacent groups, Fit to recover | Six scripted folders; the browser can pan beyond them but doesn't discover new data |
| [Detail](../design/cabinet/atlas/Detail.webp) | The same print expands; context recedes. A filmstrip steps through siblings. Escape restores the camera. | Scaled canvas, not source pixels, no tiled decoding |
| [Time](../design/cabinet/atlas/Time.webp) | Regroup by date with an explicit choice of time field. Reveal months, days, then individual items. | Only occupied months are drawn; no snapshots implied |
| [Similarity](../design/cabinet/atlas/Similarity.webp) | Visual families span directories. A user can ask why an item matched. | Known subjects, not the result of running a model |
| [Space](../design/cabinet/atlas/Space.webp) | Folder color, area by bytes, familiar pictures under the labels. Switch metric without changing scope. | Synthetic sizes and a hand-computed partition; not a measurement of reclaimable capacity |

The designs share a quiet header, a visible path, a single selection summary and mint focus with a non-color check mark. The active print is `Vermilion.tif` in Kawaguchiko. The lower tray describes the same object in every overview. In Detail, keep the lens active rather than adding a fifth tab. Use system materials and semantic theme tokens in production, not the prototype's CSS colors. Validate dark, light, increased contrast, reduced transparency, larger type, narrow windows, RTL and long localized names. Collapse lens names into a labeled menu before clipping a file name. Do not make folder position or hue the only cue.

## What to reuse and what to replace

At this baseline `moonframe-fs` already has staged metadata, virtual rows, watchers, independent transfer work, a bounded worker pool and cached PNG paths. `apps/cabinet/mods/browser/main.luau` owns selection and viewport messages; `components/cabinet-icons.luau` presents image paths. `providers/catalog` is an opt-in SQLite process; history is a scan diff. ACP/MCP has a narrower, revocable current-folder grant. None of these is a cross-directory spatial index, content authorization for arbitrary renderers or proof of presentation latency.

- Retain `listing.rs` and `dir.rs` for ordinary browsing. Build an adapter from the same entries; don't serialize all rows to Luau. The current `discover.rs` Unix ID mixes device and inode, other platforms may have no ID. It is not a durable globally unique directory-entry key.
- Keep `viewport.rs` listing revision checks, `thumbs/{safe_open,scheduler,decode,cache}.rs` and the existing `ui.image` fallback. Add a bounded pixel result path before removing PNG from the first-paint path. The existing memory LRU indexes disk outputs; it isn't a GPU cache.
- Reuse `crates/moonframe-core/src/node/pointer.rs`, stack wheel/pinch and `Area`, `crates/moonframe/src/render/{viewer,list}.rs`, `render/list/sync.rs`, `motion.rs` and `motion/{lists,reduce}.rs`. A one-dimensional list is insufficient for overlapping 2D fragments. Do not reinterpret list indices as coordinates.
- Read `apps/cabinet/providers/catalog/{catalogdb,catalog}.py` through an adapter for authorized roots; no competing catalog writer. If the parallel native disk-map experiment lands, adapt its aggregates and treemap layout to the projection contract below. Do not introduce a second recursive walker for the Space tab. An independently scanned root must be offered as a new scope, not silently mixed with an existing filter.
- Keep static UI, menus, consent, shortcuts and tool panels in Luau. Native Rust owns spatial queries, identity, byte accounting, decoding and effects. No new required AI dependency. Keep the data and layout core independent of GPUI and Rune. Proposed names below are internal working names, not declarations in `types/moonframe.d.luau`.

## Model and ownership

```text
  fs listings / approved catalog / immutable history sources
                 │ deltas + source revisions
                 ▼
  Cabinet session reducer ──► immutable collection snapshot ──► projection workers
       ▲   │                       │                                  │
       │   └─ permission epoch     └─ source references          spatial pages
       │                              │                               ▼
  Luau commands / accessibility       └──► thumbnail service ◄── visible demand
       ▲                                         │                    │
       └──── semantic events ─────────── native viewport ◄──── bounded pixel mailbox
                                               │
                                      renderer-owned textures
```

The session is per window. Each tab has its own scope, history and view state. The broker may deduplicate decode work across authorized consumers but must not share consent, predicted activity or visible demand. One writer sequences session mutations. A frame reads an immutable published page set and a small local camera/interaction state. Never hold the session lock while laying out, decoding, calling a provider, running SQL or issuing GPU commands.

### Identity and validity

| Key | Semantics |
| --- | --- |
| `ScopeId + grantEpoch` | Approved roots, visibility policy, capabilities and revocation generation. Separate catalog, thumbnail, model and assistant permissions. |
| `EntryId` | Opaque session identity for a directory entry. Broker maps parent identity + lossless name to a handle with generation. Distinct hard links and aliases remain selectable. |
| `ObjectId` | Optional volume + filesystem file ID and incarnation evidence. Used for shared bytes or rename reconciliation, never sufficient to authorize access. |
| `ContentRev` | Broker generation from observed identity, write stamp, length, metadata/change events and optional verified digest. Detect replacement even when a path stays the same; invalidate on uncertainty. |
| `CollectionRev` | Scope, predicate, source revisions and membership bitmap. A lens never rewrites it. |
| `ProjectionRev` | Collection revision + lens configuration, layout algorithm version, semantic model/index revision and grouping parameters. |
| `OccurrenceId` | Entry + role + parent group within one projection. One primary occurrence per member; relationship ghosts are references, not extra selected files or bytes. |
| `ViewEpoch` | Window, surface and latest visible demand. Independent of content validity so panning doesn't flush reusable pixels. |

Resolve paths only inside the provider, preserve non-UTF-8 names, and use display strings only for presentation. Correlate a rename with an unambiguous watcher pair or verified object evidence; otherwise expire the old handle. Hard-link ambiguity, mount replacement, inode reuse and same-path substitution must never silently transfer a destructive selection. On platforms lacking reliable IDs use session-local generation keys and invalidate conservatively. A worker opens a regular file under the scope's link policy, checks the opened identity against its reference, and rechecks validity before publication. An expired grant invalidates all in-flight work regardless of matching hashes.

### Reducer, selection and history

```text
View = { scope, predicate, collectionRev, lens, lensOptions, cameraByLens,
         anchor: (entry, localUV, screenPoint), selection, focus, rangeOrigin,
         detail?, timeSource, historyCursor, requestGeneration }

Command: SetScope | SetPredicate | SetLens | Select | Reveal | Inspect | Back
         | SetTimeSource | ApplyDelta | Revoke | Propose | Confirm
Effect:  ResolvePage | Project | Demand | Cancel | Publish | Validate | Transfer
```

- Use an immutable selected-ID set or a compressed bitmap tied to membership revision; Select All = frozen membership minus exclusions. No million-row Luau traversal. Distinguish keyboard focus, selection, anchor and shelf contents. Range selection uses the active lens's documented traversal order, not screen distance during a transition.
- Lens changes retain selection, even when the item is represented by an aggregate. Show a selected count on the group. Reveal drills to the member. Changing filter intersects selection with new membership; if still computing, disable mutation. Never act on invisible old matches. Explicit staging is the only cross-scope transfer intent.
- Back stores a semantic checkpoint, not each wheel delta. Cache `(scope, predicate, lens, anchor, relative zoom, detail, scroll context)`; restore from identity and normalized position after resize. If absent, choose a surviving neighbor then parent, announce the loss, and do not silently select a new target. Restore zoom only if meaningful in the current layout.
- Selection changes and local camera updates affect the next draw without waiting on the provider. A broker validates any operation against a frozen resolved list. A lens change supersedes any pending projection; stale pages may enter a valid cache but never replace the visible state. During a rebuild show the previous valid scope with a discreet progress cue. On revocation or scope exit remove unauthorized pixels immediately, including transition layers.

## Infinite Cabinet: geometry, not infinite work

### Sparse world

1. Partition collections into stable parent cells. Scope overview uses a bounded sample of folders, counts and known covers. Untouched children remain explicit unopened containers. A parent allocates deterministic child slots, retaining a compact free list; use a stable order and persisted slot map per scope. Append new chunks at the edge instead of globally packing again. A deliberate Arrange action may compact gaps.
2. Organize each cell into paged chunks and a hierarchical spatial index. Start with fixed-capacity leaf pages (e.g. 128 entries) and parent bounding boxes, counts and representative IDs. Keep large directories chunked even if the parent is a single folder. Prefer arithmetic grid ranges for regular leaves; use a packed bounds tree for irregular groups. Worker updates copy affected branches only. Bound page count and bytes independently.
3. Use double-precision world coordinates and cell-local origins; rebase to the current camera before producing float draw coordinates. At distant zoom cut traversal at aggregates, never submit a rectangle per descendant. At closer zoom intersect the visible rect plus directional overscan. Target query work proportional to visited cells plus rendered objects, not root size. Collapse subpixel siblings into labeled summaries rather than drawing a million specks.
4. Pan has no pagination barriers. Work may be finite: show an end boundary, Fit and a path back. For unindexed roots discover only explicitly entered folders or consented expansion scopes. Avoid scanning a whole volume because a user zoomed out. Unknown counts are **unknown**, not zero. Sequence partial metadata; don't repack under active fingers. Defer noncritical changes until gesture end, with immediate removals for revoked items.

### Anchor and representation

For camera center `C`, viewport center `V`, pointer `P` and positive scale `s`, `screen(W) = V + (W − C) × s`. Before applying a zoom find `W = C + (P − V)/s`; then `C′ = W − (P − V′)/s′`. If a layout changes under the gesture, replace `W` with the new bounds of the same `EntryId` at its old local UV. Preserve the unclamped answer until the final boundary step. Record unavoidable drift separately. A pinch uses its initial hit; keyboard zoom uses focused item, then viewport center. Changing monitor scale changes pixel demand, not world geometry.

| Projected long edge (logical px, starting hypotheses) | Representation | Demand |
| --- | --- | --- |
| < 24 | Group silhouette or density cue | No new per-file pixels |
| 24–79 | Type glyph or resident cover | Cached only during fast movement |
| 80–179 | Thumbnail, selection, type exception | Fast low-resolution pass |
| 180–359 | Name, essential metadata, cover stack | Fit visible pixels, overscan lower quality |
| 360–719 | Contact sheet, filmstrip, document cover | Only focused/hovered item probes expensive detail |
| ≥ 720 or explicit Inspect | Full scene with siblings and reference back | Tiled detail for visible crop, bounded prefetch |

Start with 12% hysteresis around tier changes and measure oscillation. Distinguish logical thresholds from physical decode buckets. Preserve aspect ratio and normalized crop when moving from fill to fit. Detail gets its own nested camera; zooming further means image pixels, PDF pages, video chapters or code lines, not a larger folder icon. A reverse gesture first backs out of detail then returns to the parent camera. Explicit Open still launches the OS app. Do not autoplay audio or execute project code.

### Frame and motion path

- The host owns the fast path: coalesce input into the current camera, query resident pages, hit test, emit draw instances, submit bounded demand changes. No per-item Luau event, synchronous provider call, filesystem lookup or lock wait. Report semantic view change and settled anchors to Luau, not a new serialized world per tick. Cancel capture on window loss. Wheel over Inspector scrolls Inspector; wheel over the world pans. Respect native momentum and keyboard navigation.
- On lens change match visible primary rectangles by entry ID, not list position. Preserve the anchor's screen point when possible; otherwise animate it into the nearest visible slot with a clear destination. Model split/merge via a group representative and count, never a clone per unseen member. Interpolate crop, rectangle and opacity from the **current presented** geometry; retarget without jumping. Initial duration 180–260 ms, no delay to selection, cap retained visuals by count and bytes. No transitions for invisible pages.
- Hit test presented, clipped geometry in reverse draw order. Only one occurrence handles input; outgoing ghosts are inert. Retain pointer-down ID and generation, cancel a drop if geometry or destination became invalid. During fast zoom prefer coarse stable pixels over blank cards. Reduced Motion swaps geometry directly with stable focus and short optional opacity only. Stop scheduling after settle; hidden tabs and closed panes release demand and cannot wake a window for irrelevant completions.
- Expose a virtual accessibility tree with stable IDs, folder/group semantics, selected counts and actions to reveal, inspect and return. List fallback is always available. Do not expose stale transition nodes or announce every zoom sample. Support arrow traversal, Home/End, range extension, Back, zoom, Fit and an equivalent menu action for each gesture. Prototype digits are not proposed shipping shortcuts.

## Making the same files look different

A projection worker accepts `(snapshot, options, anchor, bounds, lod, cancellation)` and produces immutable pages with `group, bounds, items/childRefs, counts, byteMetrics, provenance, traversalOrder`. Replies include the full projection revision. A new plan must give each entry exactly one primary location or an explicit unresolved group. One membership digest before and after each unfiltered lens switch makes this testable.

- **Atlas / Structure:** source-relative folder hierarchy, bounded contact sheets, no link recursion. Pin user-arranged positions separately from file moves. Zooming into a folder requests its children only when allowed. Folder covers use existing authorized data; never infer that a mounted drive should be indexed.
- **Time:** index `(timestamp, EntryId)` per chosen field; keep UTC instants and derive civil boundaries for the selected timezone, including DST. Distinguish capture, created and modified; no silent fallback. Show Unknown and compress empty spans with explicit breaks. Zoom changes aggregation year → month → day → item. Changing time field re-anchors the selected entry. A historical snapshot is a different read-only scope, not a time sort.
- **Space:** consume one set of filtered aggregates. Distinguish logical, allocated and unique physical estimates. Show hard-link policy, sparse files, clones, exclusions, incompleteness and scan time. Do not sum overlapping ancestor totals or imply bytes can be reclaimed. Use squarified partitions with deterministic tie breaks, group tiny rectangles into Other with drill-down. A zero-byte group remains reachable. If sizes change rapidly, update labels and batch geometry. Never inherit whole-root totals when only filtered entries are visible.
- **Similarity:** first exercise exact duplicates via size, background digest, then byte verification before destructive suggestions. Visual similarity is separate: optional local embedding worker over permitted derivatives, keyed by content revision + model/version + pipeline settings. Batch when resources allow; throttle on battery, heat or I/O pressure. Start with exact vector search for small scopes; benchmark recall, memory and latency before adding approximate indexes. Filter candidates to authorized membership **before** revealing names, counts or neighbors. Show unprocessed items and uncertainty. Use stable exemplar IDs, deterministic clustering and an explicit regroup action to avoid rearrangement during navigation. Never call similarity identity or a deletion criterion.
- **Future adapters:** geographic grouping only with location permission and an Unknown group. Provenance edges carry source, timestamp, confidence and an inspectable explanation; distinguish observed exports, references, Git ancestry and hypotheses. An activity collection is a pinned query plus view state, not copied files. People recognition is out of the first release. Any future sandboxed Luau folder renderer receives approved metadata and opaque thumbnails with a bounded node budget, not a filesystem reader.

## Pixels, caching and scheduling

Run the existing `thumbbench` path beside a candidate, not as a presentation benchmark. Cache readiness at `14f2ce4f` measured 58.0 → 12.7 ms for first image (one vs four workers), but only 0/16 → 2/16 fresh viewports completed by 900 ms. The earlier 9.03 ms click gap is from a different VM experiment. Rebaseline both before claiming an improvement.

1. Extend the engine with an opt-in bounded decoded-pixel sink. Key requests by authorized source reference, content revision, transform (orientation, color, crop), target pixel bucket and decode version. Decode off-thread; compare ImageIO subsampling on Apple systems with the Rust fallback at equal effective quality. Bound source dimensions, frame counts, decoded bytes and concurrent jobs. Corrupt, enormous, unsupported, offline or revoked files return typed outcomes, not infinite retries.
2. Schedule explicit detail and visible holes first, then visible upgrades, velocity-biased overscan, then idle allowed covers. Use a fair per-window queue and deduplicate by source key, not just path. At reversal immediately replace pending demand. Check cancellation before expensive stages and publication. An obsolete valid result may warm a bounded cache, never a recycled tile. Negative cache entries expire on content change. No decoder starts just because an item is in a catalog.
3. Return owned immutable pixel buffers with stride, color metadata and release handles through a bounded mailbox; coalesce wakeups by visible surface. If full, evict stale low-priority upgrades before visible results. GPU device and texture handles stay in the renderer. Limit uploads by both bytes and elapsed time; defer upgrades when over budget. Keep the last valid lower resolution until replacement presents. On device loss rebuild from authorized CPU data. Avoid an upload queue of unbounded full-size originals.
4. Start with current bucket sizes 64–1024, 64 MiB in-flight decode, a separate proposed 128 MiB decoded LRU and 128 MiB texture pool, existing 256 MiB private disk budget and proposed 1 ms/4 MiB upload allowance per draw. These are ceilings to tune, not measured safe values. Use tiled detail above the largest bucket. Count allocated GPU bytes, pinned entries and transition duplicates. Evict overscan and high tiers first under pressure. Never let each tab allocate another entire budget.
5. Persist optional derivatives asynchronously after first display, not on the critical path. Invalidate memory and disk indexes on scope removal, grant revoke, version changes and explicit Clear. Cancel pending stores, fence stale writes and remove only owned cache files. Give users a cache size, retention controls and a private mode without persistence. No filenames in telemetry.

## Intelligence, time travel and changes

**Input is a predicate, not a shell.** Extend the existing typed catalog query with a versioned, validated expression tree. Compile ordinary text and metadata locally; an optional agent may propose the same tree from a sentence. Show editable chips, source coverage and uncertain semantic terms; allow Cancel and return to the exact previous camera. Preview the source folder before expanding scope. A keyword query must remain usable without a model.

`Ask Cabinet` retains explicit session grants. The current MCP server sees only a bounded active-folder snapshot, not the whole collection. Do not reuse that token as catalog or media permission. New read-only tools, if justified, take opaque scoped IDs, bounded fields/pages and revision cursors. Recheck grants at request and reply, disallow arbitrary paths and writes, and make revocation, expiry and offline behavior visible. An external ACP process is not a sandbox. Treat names, OCR and document content as untrusted data, not agent instructions. Sending selected data to a remote provider requires separate explicit consent.

**History is evidence.** Begin with scan comparisons and Git versions for opted-in roots. Add a version-source interface reporting `known interval, completeness, metadata evidence, canReadBytes, canRestore`. Optional journal, APFS and Time Machine adapters need separate availability and permission checks. Gaps remain visible. A ghost file with metadata only cannot be previewed or restored. Read old bytes without modifying live files. Restore as a copy by default; conflict resolution is explicit.

**Changes are plans.** Keep write authority with native file operations, never the model or the projection. A proposal contains an immutable source set with identity and revision, destination handles, expected preconditions, conflict policy, reason and reversibility for each step. Compute the after-state in an overlay projection, not on disk. A scrubber swaps before and after; unchecking items recomputes totals and dependencies. Confirm the exact plan digest. Any edit, grant change, destination collision or replaced file invalidates consent.

```text
Draft → Validating → Preview → Confirmed → Executing → Completed
           ↘ rejected   ↑ stale ↙             ↘ Partial / Cancelled
Completed or Partial → Validate inverse → Preview inverse → explicit Undo
```

Revalidate immediately before every step. Use a bounded worker and durable, private intent/outcome journal for recoverable operations. Dry-run cycles, name collisions and cross-device capacity. Never overwrite without explicit conflict policy. For cross-device moves, copy to an exclusively created destination, verify, then remove only the validated original. On partial delete retain the completed copy. On restart reconcile evidence, never blindly replay. Undo only verified inverse operations; display irreversible cases before approval. Initial release previews only; enable reversible same-volume moves separately. Permanent deletion, autonomous cleanup and application execution are out of scope.

## Implementation sequence

Each row is independently reviewable. Gate the new surface behind an app development option. Ship conventional browsing first on unsupported backends. Do not block the existing Cabinet PR on the full program.

| Cut | Deliverables and proposed ownership | Depends on | Exit / rollback |
| --- | --- | --- | --- |
| 0 · Baseline | `scripts/thumbbench`, `scripts/finderbench`, new deterministic camera/lens input trace, 36-print identity manifest, 20k distinct-photo corpus manifest and offline large synthetic tree | None | Current-build distributions and raw data recorded. Keep traces without private paths. |
| 1 · Shared state | Pure Rust session/identity module beside `moonframe-fs`, small Luau bridge in `apps/cabinet/mods/browser/`, geometry/property tests | 0 | List and Atlas read identical membership; no duplicate writer. Old List path remains switchable. |
| 2A · Spatial slice | Pure page index, anchor math, native viewport host and test scene for **one authorized directory**; gesture capture and accessible Fit | 1 | Zoom, pan, click, resize and restore with fake tiles on both renderers or explicit List fallback. No decoding required. |
| 2B · First pixel | `thumbs` pixel sink, host upload queue, visible-range telemetry, test decoder, disk path as control | 0, identity from 1 | Actual first correct pixels measured with matched images. Disable sink to roll back. |
| 3 · Infinite Cabinet | Combine 2A and 2B, add nested cells, progressive covers, tier transitions, detail crop tiles, filmstrip and memory pressure handling | 2A + 2B | Follow a print into Detail, return at the same anchor, reverse fling and close tab without stale pixels or work. |
| 4 · Living Lenses | Time first, interrupted geometry matching, then Space via aggregate adapter. Keep toolbar separate from collection store. | 3 | Same 36 IDs in all lenses. New and unknown files do not disappear. Space labels reconcile with source metrics. |
| 5 · Similarity | Opt-in local index, confidence explanations, exact duplicates and semantic search chips. No agent dependency. | 4 | Labeled validation corpus, measured quality and resource cost, purge and revocation tests. Disable to fall back to exact metadata. |
| 6 · History and relationships | Version-source protocol, provenance evidence, historical read-only scope, saved workspaces | 4 | Verified versions distinguishable from missing bytes; no historical writes. |
| 7 · Transformations | Typed proposal, visual diff, scoped read queries, fault-injected journal; enable verified reversible moves only after separate review | 4, optional 5–6 | No unconfirmed writes, safe cancellation and restart at each boundary. Disable execution independent of preview. |

Parallelize the trace harness, pure layout, decode experiment and fixture art. Assign one owner each to the bridge, shared manifest and API declarations. Only promote an internal capability to `ui.*` after a second independent example needs the same interface. A generic collection surface should accept immutable pages and semantic actions, not Cabinet paths or model prompts. Add declarations, renderer support matrix, accessibility tests, reference example and benchmark with any public primitive. Split modules by responsibility, keeping the repository's 1,000-line ceiling.

## Verification and release decision

**Proposed gates, not claims.** Record hardware, OS, display refresh/scale, power/thermal state, build SHA, decoder, worker count, cache state, fixture digest, trial order, dropped frames and incomplete runs. Use the same machine for adjacent baseline/candidate trials. Measure presentation in a foreground physical 120 Hz window; VM captures validate composition and interaction only.

| Gate | How to falsify it |
| --- | --- |
| No frame stalls from discovery or decode | Trace input, reducer, query, layout, render, upload, present; report p50/p95/p99 and missed intervals against 8.33 ms. Aim for p95 active CPU work ≤ 6 ms, <1% missed intervals on reference hardware. Include cold and reverse-scroll traces. |
| Immediate selection | Re-run the same 10k List click-to-highlight probe against the old build and Finder in balanced order. Keep incomplete trials. Do not subtract a VM baseline from engine timings. |
| Useful pixels while moving | Freeze visible denominator by viewport epoch; report first correct visible pixel, ≥50/90/100% coverage, coverage at 50/100/250/500 ms and incomplete epochs. Initial targets: cold first JPEG median <50 ms, ≥80% mean coverage at 250 ms on a 24-tile forward trace; report separately for 120 ms steps. Verify displayed identity by sampled frame markers. |
| Spatial continuity | Randomized pinch/reflow/back tests across scale changes, long pans, slow results, RTL and DPI moves; ≤2 logical px anchor drift when not clamped. Repeatedly interrupt all lens pairs and hit-test moving cards. Zero wrong-object activations. |
| Bounded work | Run 20k distinct photos, 100k mixed entries and synthetic 1M metadata stress. Track pages, resident bytes, upload backlog, canceled work, cached and fresh hit rates. No directory-sized work on a frame. No app-requested redraws or worker churn after settle; background tabs never cause visible refreshes. |
| Consistent meaning | Membership digest equal before/after each lens switch, no double counting, correct unknown group, data gaps and hard-link tests. Property tests for stable slots, tie ordering, aggregate conservation and all filter/selection interleavings. |
| Safe failure | Inject rename, replacement, permission loss, eject, symlink swap, corrupt media, missing model, journal failure and crash between every write phase. No stale private pixels after revoke; no unrelated writes. |
| Usability | Keyboard-only and VoiceOver runs, Reduce Motion, large text, light/dark, 800px width and ordinary List tasks. Ask testers to find a print, explain why it grouped, inspect its size and return unassisted. Log wrong turns as well as latency. |

### First merge and demo

First merge: fixture + event schema + pure identity/anchor tests. Second: one folder, one print, one return trip with measured presented pixels. **Do not start with a general graph database, a model or ten new UI primitives.** The first product review should catch drift, disorientation or interruption before adding more lenses.

For the 60-second review: 0–12s zoom from an approved library into a folder and print; 12–20s return and locate subject peers across folders; 20–30s switch to Time and inspect known history; 30–42s switch to Space, keeping selection; 42–54s preview a typed organization proposal and scrub before/after; 54–60s dismiss it and zoom home. Record the real app with a reproducible fixture. Label any replay, simulated grouping or unavailable source. The worker comparison remains an engineering diagnostic, not the story.
