# Cabinet: a visual file browser that keeps up with your hands

**Design follow-up:** [Infinite Cabinet and Living Lenses](cabinet-atlas.md) · [interactive study and five concept boards](../design/cabinet/atlas/README.md). The phases below retain their original baseline.

Implementation roadmap, not a list of shipped features. [Cabinet today](../apps/cabinet/README.md) · [original plan](cabinet.md) · [measurement method](../scripts/finderbench/README.md). Baseline for this plan: `03332651`. Rebaseline before changing a hot path.

**First release:** open a folder of 20,000 photographs, start scrolling before the first decode finishes, reverse direction, enlarge a tile, open Quick Look and return to the same place. The browser stays interactive, sharp thumbnails appear where the eye is looking, and the user never waits for an animation. Build and measure that sequence before adding background indexing or a new navigation model.

## What exists and what to change

| Existing path | Keep | Missing piece |
| --- | --- | --- |
| `crates/moonframe-fs/src/{dir,listing,workers,watch}.rs` | Immutable virtual listings, cached indexes, scan and preview generations, separate FIFO writes | Stable item and content identities, progressive cold listings, bounded thumbnail work independent of the single preview |
| `apps/cabinet/components/cabinet-{list,icons,columns,gallery}.luau` | Virtual rows, row memoization, shared folder artwork | Image tiles currently pass the source path to `ui.image`; request a size-specific representation instead. A folder listing is not a grant to display arbitrary source files. |
| `crates/moonframe/src/render/{list,images}.rs` and `render/list/sync.rs` | Visible window calculation, overscan, existing image restrictions | Distinguish visible from built rows; bind requests to actual painted tiles, not Luau evaluation. Avoid path resolution, metadata reads and full-image decoding on a frame. |
| `crates/moonframe/src/motion.rs`, `motion/lists.rs`, `types/moonframe.d.luau` | Pane and state transitions, keyed enter/leave, animation speed, wheel/pinch and smart zoom | Interruption, cross-layout geometry matching, viewport anchoring and motion policy for shared content |
| `crates/moonframe-media/engine/src/{files,thumbs,waveform}.rs` | Probe, filmstrip, peaks and scrub behavior | Demand-driven frame extraction with bounded cost; don't start a full media probe for each visible file |
| `crates/moonframe-{audio,git}`, existing document, Markdown, image viewer and timeline controls | Playback, repository and preview capabilities where they fit | Thin opt-in adapters with explicit lifetimes, not a second implementation inside the browser |

Keep the existing app usable at each merge. Put experimental switches in development configuration; unsupported systems keep their current icons, file operations and keyboard paths. No new mandatory media dependency for a basic file browser.

## Delivery sequence

Each row is a reviewable outcome. Split runtime changes and Cabinet adoption where they can ship separately. Each runtime change needs a small example, API declarations, focused tests and a benchmark when it touches a frame.

| Order | Deliverable | Depends on | Exit test |
| --- | --- | --- | --- |
| 0 | Fixtures, trace replay, frame and worker counters | Current app | Reproduce the existing behavior and costs without a new renderer |
| 1 | Stable identity, selection and incremental discovery | 0 | A selected item survives reorder and revalidation; navigation never acts on an old entry |
| 2 | Vertical slice: one image decoder, one worker, one visible grid | 0, identity from 1 | Real image pixels appear; scrolling away stops demand; no untrusted path API |
| 3 | Bounded parallel scheduler, memory and persistent caches | 2 | Same output with one or many workers; fresh, warm and pressure tests pass |
| 4 | Gallery, preview and list integration; live comparison | 3 | Publish raw serial/parallel and user-visible timings; independent reviewer can replay |
| 5 | Interruptible navigation, Quick Look and reflow | 0, 1; use 3 for image transitions | Rapid reversals never lose focus or leave a ghost tile |
| 6 | Continuous zoom, living folders and hover previews | 3, 5 | Anchor stays put through a column-count change; no idle work |
| 7 | Shelf, multiple selection and reliable transfers | 1 | Mixed-source operations survive partial failure without losing track of files |
| 8 | Local query engine, storage map and recent changes | 1; share an optional catalog | No scan outside chosen roots; clear incomplete results and storage limits |
| 9 | Rich media, developer tools and optional semantic search | 3, 6 or 8 as applicable | Each extension can be disabled independently, with zero idle cost |

**Cut lines:** ship 0–4 as the thumbnail release. Start 5 in parallel once identity is settled. Ship 5–6 as the visual navigation release. Treat 7–9 as independent products, not prerequisites for making browsing fast. Do not hold the current Cabinet PR open for the entire roadmap.

## 0. Measure the actual interaction

Extend `just finderbench` for provider regressions; add `just thumbbench` for deterministic scheduler/decoder runs and a separate foreground replay for presentation. Keep fixture creation outside timed sections. Use seeded, redistributable local assets and record the manifest hash, dimensions, orientation, codec and expected output. Never publish personal file paths.

- **Correctness fixture:** asymmetric color targets, portrait EXIF rotations, transparent PNGs, wide gamut, very tall panoramas, identical filenames in different roots, renamed/replaced files, missing and truncated data, symlinks, FIFOs, permission failures and offline placeholders.
- **Throughput fixture:** 20,000 distinct photographs or generated equivalents, with a smaller CI subset. Report synthetic and camera data separately. Include small, 12 MP and 48 MP inputs, embedded previews and images without them. Add HEIC, RAW, PDF and video as separate suites as decoders land. No duplicated hard links masquerading as cold files.
- **Navigation fixture:** flat 10k/100k directories, nested mixed folders and an opt-in million-entry stress run. Separate enumeration, first usable screen, final sort, memory high-water mark and subsequent cached entry. Include an artificially slow filesystem and an active copy.
- **Replay:** open → wait for first screen → scroll ten screens → reverse → resize and pinch → open/close preview → switch folders mid-decode → revisit → restart → hide window → idle. Record viewport, scale, input timestamps, selection and expected visible identities. Also replay with thumbnails off.

Trace demand, queue, read, decode, resize, cache, upload, first draw and presentation separately. Record p50/p95/p99, missed refreshes, visible coverage at 50/100/250/500 ms, time to first/50%/90%/100% correct visible thumbnails, canceled and discarded work, bytes read, peak CPU/GPU memory, cache hits and idle wakes. Freeze each coverage denominator at the viewport epoch; report unsupported files and failures separately, never as successful thumbnails. Use monotonic clocks and buffered trace export off-thread. A draw callback is not proof that pixels reached the display; extend the existing screen-capture probe with known tile markers for end-to-end runs.

### Initial budgets, not results

| Interaction | Acceptance target and test conditions |
| --- | --- |
| 120 Hz browsing | 8.33 ms frame interval. Report p95/p99 work and missed frames on a foreground 120 Hz Mac, including fast scroll while decoding. A VM is for functional capture, not certification. |
| Selection | Correct highlight on the first render after dispatch, even if another transition is running. Track input-to-captured-highlight separately. |
| Cached navigation | Under 8 ms p95 for input dispatch through ready-to-draw cached listing; no synchronous revalidation. |
| First cold photo | Under 50 ms p50 from visible demand to first correct displayed thumbnail on a named local SSD, JPEG fixture, empty app caches. Also report folder-open-to-first-pixel including enumeration. |
| Warm viewport | Resident textures available on the next draw; report memory, disk and OS-warm cases separately. |
| Pressure and idle | Bounded queues and memory, no new frames or polling once settled, no hidden-tab upload or redraw. Report cold RSS, peak and settled delta. |
| Scale | Keep 100k selection independent of total count; demonstrate usable first screen and measured memory at 1M before claiming support. |

The previous 30-click VM comparison was 39.685 ms median for Finder and 48.715 ms for Moonframe, one completed order only. It measured highlighting, **not** image generation or frame time. Re-run selection with and without thumbnail traffic, balanced orders and identical settings. Do not infer a Finder speedup from a worker benchmark.

## 1. Identity, viewport and progressive listings

1. In `moonframe-fs`, distinguish a directory entry key (parent identity + lossless name, stable across sorting), a file identity (volume + file ID where reliable), a content version (size, high-resolution change/modify time and watcher invalidation), and a listing revision. Do not hash paths or stat files in Luau. Two hard links can share pixels but must remain separate selectable rows. Drive rename continuity only from confirmed moves or unambiguous identity matches.
2. Keep row numbers for fast access, not as persistent identity. Store the focused item, selected set, range anchor and top visible item plus offset by entry key. Map them on revision change; clear invalid targets before accepting an operation. Never silently apply a command to filtered-out, replaced or stale selections. Key motion by window, pane and entry, not by recycled tile index.
3. Instrument `dir::scan` first. For slow cold listings, enumerate names and cheap type information before optional metadata. Publish an immutable provisional page when the first viewport can be filled, then coalesce updates and atomically swap to the final sorted index. Expose “Still loading” and unknown counts, not a false total. Keep provisional order stable while interacting; preserve the scroll anchor on commit. Defer size/date order until keys are known. Avoid repeated full-array clones, full sorts per batch and one message per file.
4. Preserve latest-wins navigation and existing preview/transfer isolation. A canceled scan never replaces a newer result. Reuse unchanged snapshots. Account for bytes as well as entry counts, including visible columns; profile compact names, shared parent paths and index widths before introducing a disk-backed index for giant folders.
5. Test reorder while selecting, rename during preview, a hard-link pair, case-only rename, non-UTF-8 names where supported, watcher bursts, disconnected volumes and back/forward during enumeration. Run the actual Luau workspace tests in `crates/moonframe-fs/src/ui_tests.rs`.

## 2–4. Thumbnail pipeline

### Ownership and API seam

```text
fs scan → immutable row with opaque source reference → Luau requests a box
    → visible/overscan demand after layout → per-process scheduler
    → memory / disk / decoder → bounded decoded surface queue
    → renderer upload → invalidate only current subscribers → present
```

Start with a private native service and one consumer in `cabinet-icons.luau`. Keep filesystem authorization and row identities in `moonframe-fs`, decode/cache policy in a small optional Rust library, and GPU resources in the renderer. The provider must not depend on GPUI. Use a narrow registry owned by the workspace to bridge source references and the service. Audit existing asset handles and native data support before inventing a new value type. No global table retaining every entry ever enumerated.

Proposed Luau shape, **not an existing API**:

```luau
ui.thumbnail {
    source = entry.thumbnail, -- opaque, scoped to this workspace and provider
    width = side, height = side, fit = "contain",
    fallback = file_icon { name = entry.name, dir = false },
}
```

Prefer extending `ui.image` if it can express the same contract without changing ordinary images. Avoid a public `ui.animated_grid` or `ui.scrubber` until a second consumer establishes the common behavior. Update node parsing, renderer, Luau declarations, documentation and negative tests together. Keep binary pixels, absolute source paths, decode state and per-frame progress out of provider snapshots.

- **Authority:** resolve only provider-issued references for entries the workspace may read. Verify the requesting owner, source lifetime, open file identity and revision on a worker. Never accept a constructed path as a capability. Use safe regular-file opens, reject special files, do not follow a swapped symlink, and avoid triggering cloud downloads, network mounts or external preview handlers without consent. Release references on unmount or permission loss. A cache hit must not bypass current authorization.
- **Demand:** collect actual visible bounds in the renderer. `ui.list` builds overscan; construction is not evidence of visibility. Submit a deduplicated diff per window after layout. Remove demand when hidden, clipped, closed or recycled. Use a separate viewport epoch from content version: moving a tile changes its priority, not the pixels it needs. No Luau progress callback per completion.
- **Completion:** return an immutable result keyed by content and representation. Check live subscriptions again before upload and paint. A photo shared by Gallery and the inspector decodes once. Dropping one subscriber does not cancel another. If nobody needs it, stop before the next expensive step; a late non-interruptible decode cannot paint a recycled cell.

### Scheduling and backpressure

Begin with one worker and a deterministic fake decoder. Then add configurable workers, a bounded priority queue and a byte semaphore. Tune the following starting values from traces, not core count alone:

| Class | Demand | Policy |
| --- | --- | --- |
| A | Explicit Quick Look, focused item or scrub target | First opportunity, latest position only; never starve the visible grid |
| B | Visible empty cells | Center/reading order initially; fill holes before upgrading resolution |
| C | Visible quality upgrades, next screen in scroll direction | Fewer requests at high velocity; drop on reversal |
| D | Folder covers, neighboring pages and speculative work | Only with spare capacity, cancel first; never crawl a directory tree |

- Start at `max(1, min(available_parallelism - 1, 6))` using saturating subtraction. Benchmark 1/2/4/6/8 workers and the platform decoder's own threads. Cap per-volume reads separately; serialize expensive remote work when explicitly enabled. Leave capacity for input, scanning and transfers. Reduce speculation on battery, thermal pressure or slow storage.
- Bound pending work to visible demand plus at most one screen of speculative candidates per active window, with a process cap and fair sharing. Deduplicate before enqueue. Use aging within the current viewport, not an unbounded FIFO. Never block the renderer on a full channel: retain the latest desired set and retry when capacity frees, not on a timer.
- Reserve decoded bytes before work and reject excessive dimensions, frame counts or unsupported types. Check cancellation before open, decode, encode and upload. Use a separate bounded path for disk writes. Isolate decoders that cannot meet safe runtime or memory bounds; a timeout alone does not stop native code.
- Start at a 1 ms upload budget per frame and a byte cap; carry the rest to the next visible frame. Coalesce completions into one wake per affected window. Never rescan the directory or rebuild all Luau rows when one image arrives. Measure texture release on scroll, close and GPU reset.

### Decode and caching

1. First implement JPEG/PNG orientation, transparency, aspect fit and color conversion. On macOS test ImageIO downsampling directly from source and embedded previews against a portable decoder. Choose the smallest sufficiently sharp representation for physical pixels including display scale. Never decode a full 48 MP image merely to draw a 96-point tile. Keep an older smaller representation while a larger one loads.
2. Add HEIC/RAW embedded images and PDF first pages next. Try AVFoundation frame generation and the existing media engine side by side for movies. Use Quick Look Thumbnailing only for approved local types, off the UI thread, after validating access, cancellation and handler isolation. Unsupported formats retain document icons. No automatic archive expansion or media playback.
3. Key the cache by source namespace, file identity/version, representation kind and page/time bucket, pixel-size bucket, orientation/color policy and decoder version. Start with 64/128/256/512/1024 px buckets. Fit/crop at render time when possible. Use a conservative invalidation strategy on coarse timestamp volumes; include watcher epochs or a worker-side fingerprint where required.
4. Separate window-visible texture pins, a process-wide decoded LRU and a private on-disk cache. Trial ceilings: 128 MiB decoded, 128 MiB textures, 2 GiB disk, plus a separately measured in-flight budget. Charge actual stride and texture allocation, not compressed bytes. Under pressure drop speculation, evict unpinned large variants, then lower resolution. Never let visible pins defeat the hard cap.
5. Write atomically to a versioned cache outside watched roots with user-only permissions, opaque filenames, batched access accounting and off-thread eviction. Handle corrupt entries, schema upgrades, disk full and concurrent writers. Provide cache size/clear controls and a no-persistence mode. Avoid persistent previews of external/private sources by default. Purge revoked or trashed content where identifiable. Negative-cache unsupported files by revision; retry transient errors on a new demand or explicit retry, not via idle polling.
6. Integrate Icons → Gallery stage and filmstrip → Quick Look and inspector → optional List/Columns thumbnails. List remains cheap by default. Keep `cabinet-folder` as the instant fallback. Show no spinner per tile; use an 80–120 ms crossfade only for a visible, newly ready image, never on a resident cache hit or while flinging.

### Live serial versus parallel demonstration

Build a small developer example driven by the same service, not a simulated animation. Controls: fixture, pixel bucket, worker count, cold/warm mode, start, cancel, replay and export. Two equal grids show completed tiles, elapsed time, throughput, visible coverage, CPU, peak memory and failures. Both modes use identical decode quality, queue order, upload policy and total work. Validate output dimensions, orientation and representative pixels.

**Presentation mode** runs both sides together with isolated caches and labels CPU/storage contention. **Measurement mode** runs each alone in randomized balanced blocks (at least five pairs per configuration), then plays their captured completion traces side by side on one clock. Label replay explicitly. One worker is not necessarily one OS thread: report framework-internal parallelism. Report speedup as paired serial time / parallel time for the same successful output set. Keep failures, aborted trials and thermal notes. Empty app caches do not imply a cold OS page cache.

Publish the fixture generator, build flags, hardware, OS, display refresh, sample counts, raw CSV, percentile method and code revisions next to the existing case study. Include a separate Finder comparison only if the same viewport, source files, thumbnail sizes and visible-quality criterion can be reproduced. Do not call a decode throughput ratio a UI speedup.

## 5. Motion that explains navigation

Use `motion.rs` for timing and existing keyed transitions for panes and entry/exit. Add a private, bounded per-window geometry registry only for participating visible elements. Record the old rectangle, clipping, scroll offset and pinned visual; lay out the new state once, then animate the visual transform toward its final rectangle. Keep file state and focus authoritative from the first frame. Do not run layout, filesystem reads or Luau `update` at animation frequency solely for interpolation.

| Interaction | Behavior | Initial timing |
| --- | --- | --- |
| Select or arrow through files | Highlight immediately. Optional short accent settling, never trail a moving selection. | 0–80 ms |
| Open folder / Back | Expand from the clicked tile; reverse to the restored anchor. If absent, use a short directional fade. | 160–210 ms |
| Open / close Quick Look | Carry the same image into the preview, swap in sharper pixels, return to its live tile. | 180–240 ms |
| List ↔ Icons ↔ Gallery / resize | Match visible item identities across layouts, transform images, fade labels independently. | 140–200 ms |
| Sort, filter, insert, delete | Move surviving visible items; fade entering/leaving items only. Never animate recycled rows during normal scroll. | 100–180 ms |
| Show inspector / drag stack / drop | Use existing pane transition, gather a small stack, settle at a confirmed destination. | 100–180 ms |

- Retarget from current interpolated geometry on reversal. Give each transition an owner, generation, end condition and cancellation path. Bound retained rows and textures. Fall back to a simple fade for missing, offscreen, very distant or too numerous matches. Never retain a whole directory or hidden window for a transition.
- Use paint-time transforms with correct clipping and hit testing; noninteractive ghosts have no accessibility or pointer targets. Align input with the displayed item or snap to final layout before handling a new gesture. Unmount immediately on permission loss. File operation success, not animation completion, determines whether an item disappears.
- Honor system Reduce Motion and Moonframe animation speed, with a zero-duration path that also releases resources. No inertial motion after a direct gesture is canceled. Hidden windows snap to rest; an idle window schedules no frames. Add springs only if existing curves cannot handle interactive retargeting.
- Test with a fake clock at 60/120 Hz, rapid open/back/open, scrolling the source away, resize mid-flight, deletion during Quick Look, app deactivation and accessibility settings. Assert focus restoration, no invisible hit targets and zero retained work at rest.

## 6. Continuous zoom, living folders and scrubbing

### Zoom anchored to an item

Start with the existing icon slider and `wheel.zoom`. Track the entry key and fractional point within its tile under the pointer, or the focused tile for keyboard zoom. Compute new cell size and column count from actual available width; map the same key to its new virtual row and compensate scroll by the anchor delta. Clamp only at content bounds. Keep the previous texture during the gesture and request upgrades only when crossing a size bucket with hysteresis.

- First deliver continuous icon sizing and reflow without jumps. Then try dense list → icons → contact sheet → single-item preview as opt-in thresholds with hysteresis. Keep explicit view commands, double-tap smart zoom and a reset action. Preserve selection, inspector and per-folder return state. Do not hijack app-wide accessibility zoom or horizontal column scrolling.
- Direct manipulation tracks the gesture without easing; animate only the final settle. Distinguish zoom, horizontal scrub and scrolling before taking ownership. Test column-count boundaries, live filter changes, monitor scale changes, mouse-only and keyboard-only use. Target ≤2 logical px anchor drift away from edges.
- Parent-directory zoom-out is a later experiment. Show a labeled parent affordance first; never start scanning siblings or change directory from a tiny accidental pinch.

### Living folders

1. Keep the plain SVG for small rows and as the instant fallback. In larger tiles compose at most three cached covers behind a recognizable folder front. Prefer already-known children, stable ordering and non-hidden local media. Only mark a folder empty when enumeration confirms it.
2. On a settled viewport, allow a bounded sample of immediate children for visible folders only. Start with one background sampler, a strict entry/time budget, no recursion and no extra watchers per folder. Skip inaccessible, external, cloud and private locations by default. A timeout yields the ordinary icon, not an empty-folder indicator.
3. Give photos a contact stack, video a filmstrip, music an album cover and documents a page edge. Use repository badges only when developer mode supplies data. Invalidate on known child changes. Offer a privacy toggle to disable covers and clear their cache.
4. After a short hover dwell, fan out covers and scrub horizontally. Cancel on leave, scroll, drag or navigation; keep the folder as a single accessible target. Provide a keyboard preview equivalent. Measure extra directory opens per screen and require zero new opens after settling.

### Rich previews

| Type | First slice | Follow-up and limits |
| --- | --- | --- |
| Video | Poster plus horizontal seek to a bucketed frame | Coalesce seeks, prefer keyframes and reuse nearby frames. No autoplay or audio on hover. |
| Audio | Cached peaks and duration | Explicit play/pause, one active stream, stop on navigation. |
| PDF / image | First page or oriented thumbnail, page count / dimensions | Page scrubbing, camera details and palette on demand; hide location metadata by default. |
| Code / Markdown | Bounded text and syntax highlighting | Render local Markdown without scripts, remote resources or automatic link navigation. |
| Archive | Read-only bounded member listing | No extraction on preview. Cap members, nesting and expansion; reject unsafe member paths for later extraction. |
| Font / 3D | Sample text / static poster | Custom sample and interactive rotation only with isolated, resource-limited decoders. Unsupported files use the system Open action. |

Share the same preview state machine: idle → dwell → requested → showing → canceled/error. One active scrub target per pointer; latest position wins. Keep a useful fallback on error and never hold up normal selection. Add specialized controls only after video and PDF prove which gestures are common.

## 7. Shelf and transfers

- Implement command-toggle, shift-range, select all, keyboard extension and drag stacks before persistent shelves. Model large selections as a snapshot plus exclusions, not a million Luau tables. Freeze the operation set on dispatch and show the selected count. Explicitly distinguish the shelf from hidden browser selections.
- Add a collapsible bottom shelf using existing drag/carry, drop and pane primitives. Dropping onto it collects references, not copies. Deduplicate identical entries, preserve order and origin, support removal, undo collection, keyboard add and clear. Never start a move by merely dropping a file on the shelf.
- Start session-only. Later add named shelves and opt-in private persistence with identity checks on restore. Mark missing, moved, revoked or offline sources; let the user relink or remove them. References do not grant permanent access. Default to no content previews when a volume is unavailable.
- Extend the existing transfer FIFO with job IDs, progress, cancel at safe boundaries and per-item outcomes. Preflight destination conflicts and source changes off-thread. For cross-volume moves, stage and verify the destination before removing the source. Handle interruption, disk full, same-file moves, directory cycles and partial batches. Preserve failed entries for retry. Never promise undo when the backend cannot guarantee it.
- Release copy/move first; then OS sharing, batch rename with dry-run/collision detection, and archive creation. Test failures mid-batch and recovery after restart. Keep progress out of hidden windows; report visible aggregate changes at bounded frequency.

## 8. One optional catalog, three views

Do not build three independent recursive scanners. Define an opt-in root session, excluded paths, mount policy, cancellation, progress and a freshness watermark. Use system indexes where appropriate and a bounded portable walker elsewhere. Store only required metadata in a private, versioned local database; a single writer batches changes. No catalog is needed to browse. Pause speculative work under pressure, exclude app caches and never follow directory symlinks recursively. No full-home watch by default.

### Search

Parse fielded queries into a typed predicate tree. Start with name, extension, kind, size, dates and root; convert `videos larger than 1GB` or `pdf modified yesterday` into removable, editable chips. Use local calendar boundaries, documented units and visible scope. Treat unknown phrases as text, not commands. Keep current-directory filtering independent from recursive search. Stream ranked pages, cancel older queries and anchor selection through new results. Explain incomplete coverage and missing permissions.

Add dimensions, screenshots and duplicates only when metadata exists. Group duplicates by size, then a partial fingerprint, then full content verification before any destructive suggestion. Never equate similarity with equality. Distinguish multiple names for the same inode. For “not opened in a year,” indicate unavailable or unreliable access dates. Semantic search is a separate optional local index with explicit model download, disk estimate, deletion and no network fallback.

### Disk map

Publish incremental subtree totals with scan status; distinguish logical, allocated and estimated reclaimable bytes. Account for hard links, sparse files, snapshots and clones; don't promise exact recoverable space on copy-on-write filesystems. Start with a keyboard-navigable treemap and equivalent sorted table. Drill down with breadcrumbs and animated focus, aggregate tiny nodes, preserve layout while batches arrive. Add sunburst and change-over-time only after readability and accounting tests. Opening a node navigates; deletion always goes through normal reviewed file operations.

### Recent changes

Record metadata deltas only for opted-in roots, with explicit retention and clear-history controls. Begin with “since last visit” groups for additions, modifications, moves and removals. Coalesced watchers are invalidation signals, not an audit log. Reconcile snapshots after sleep, dropped events or reconnect and mark gaps. Distinguish inferred moves and unknown removals from confirmed Trash actions.

Use the existing timeline ruler for a later read-only time scrubber. Load nearby checkpoints on demand and diff only visible rows. Label historical states and disable live actions on stale entries. **This is not a backup.** Offer Restore only when a verified Trash, version or backup provider can supply the actual contents. Removing a root purges its retained catalog, history and associated derived data.

## 9. Developer mode

Opt in per workspace. Detect repositories off-thread, reuse `moonframe-git` for a shared per-repo status snapshot, and map badges only to visible rows. Coalesce invalidation; no subprocess per file. Add branch/worktree information, a `.gitignore` visibility toggle and a bounded diff inspector. Then wire an optional terminal drawer and explicit Open in Editor/agent commands with argument-safe path handling. Never execute project code on browse. Dependency-size reports reuse the storage walker; `target` and `node_modules` are review candidates, never automatic cleanup. Test large monorepos, nested repositories, untrusted folders and disabled-mode process counts.

## Release checks and decision points

- **Correctness:** fake scheduler/clock tests for demand churn, duplicate consumers, stale completion, cache corruption, quota pressure and hidden windows. Real Luau workspace tests cover every view. Add platform decoder fixtures and portable fallback CI. Validate keyboard navigation, screen-reader names, contrast, high zoom and Reduce Motion.
- **Performance:** run matching release builds back to back on the same hardware and replay the same inputs. Include `just finderbench`, the new thumbnail suite and frame logs (`profiler` + `MOONFRAME_FRAME_LOG`). Add `just tabbench` for shared renderer changes as a secondary regression check, not a Cabinet metric. Report negative results and variance, including any regression in plain folders with thumbnails off.
- **Visual evidence:** capture the real app, light and dark, before/after at matching window sizes. Include loading, partial coverage, settled grid, Quick Look return, failed files and reduced-motion behavior. Record a short real-time navigation clip and a clearly labeled benchmark replay. Do not replace historical data with results from a different revision.
- **Maintenance:** run `just types apps/cabinet`, `cargo test --locked --release -p moonframe-fs`, affected crate tests, format/lint, `just check-file-size` and `just check-sorted`. Keep runtime modules small and feature-gated. Document cache location, clearing, resource controls and unsupported formats in the example README.
- **Stop conditions:** do not increase worker count if coverage improves at the expense of input latency; do not ship persistent caches before revocation and eviction tests; do not add a second grid renderer before profiling the current virtual list; do not turn on background cataloging, folder sampling or semantic processing globally.

### First implementation PR

Add the seeded fixture generator, event schema, single-worker reference path, fake decoder tests and a minimal opt-in Icons viewport. Compare current `ui.image` behavior against the reference on the same local assets. Prove correct pixels, cancellation on rapid scroll and no hidden work. Use those traces to choose the scheduling, cache and upload budgets for the next PR. Leave the other views and default behavior unchanged until that evidence exists.
