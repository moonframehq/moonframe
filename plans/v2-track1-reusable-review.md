# V2 Track 1: Reusable Review Layer (Studio + Explorer + Relay)

Converges the bespoke host review routing across `live_studio`, `live_explorer`,
and `relay` into one reusable framework review controller and declarative UI
driven by Luau `ui.width_decision` declarations and explicit host grants, with
zero app-specific Rust dispatch.

## 1. Audit of Prior Host Wiring

Before convergence, three independent host pipelines implemented the same
review lifecycle with duplicated state machines, wake queues, and UI builders:

| Surface | Pick & Grant | Replay & Preview | Bespoke Host Code Audited |
| --- | --- | --- | --- |
| `live_studio` (`studio_window.rs`, `examples/live_studio/{host.rs,review.rs}`) | Shell state + `inspect-layout` semantic action (`studio.select`) | `LocalReview::prepare` + `ComponentJob::inert_subtree("studio-label")` + `LocalPreview::inert_view(0)` | Hard-coded `match msg["app"] { "files" => "file-line", "inbox" => "message-line" }` switch, bespoke `WindowAgent::local_host` channel bridge, bespoke `Pending`/`History` tickets. |
| `live_explorer` (`studio_window.rs::live_files_review`, `examples/live_explorer/{mod.rs,window.rs}`) | Selected `explorer.select` row + `ThresholdGrant` / `ThresholdMode` | `ThresholdMode::prepare_local` + `ThresholdJob::sample_width` + `ThresholdJob::run` | Second bespoke `WindowAgent::local_host` channel bridge (`Window::call`), hard-coded owner/feature/constant/widths, bespoke `Host { job, preview }` ticket state. |
| `relay` (`proposal/layout.rs`, `e2e/relay_shared.rs`, `e2e/relay_transfer.rs`, `moonframe-rune/src/tests/relay.rs`) | Visible pointer hit `LayoutHit -> LayoutPick` (private row, `semantic_action() == None`) + `LayoutGrant` | `LayoutSession::prepare` + `LayoutJob::run_inert` + `LocalPreview::take_all_inert_workspaces` | Hand-wired `LayoutSession` stages in `relay_shared.rs`, Relay-specific `preview_mounts` + `transfer::summary` strings, inline Luau `confirm.luau` shell string in `relay_transfer.rs`. |
| `proposal/{module,site,prefix}` | `ComponentReview`/`LocalReview`, `SiteGrant`/`SiteEdit`, `prefix` | Bound ticket (`Arc<()>`) + `ComponentReplay` | Reusable low-level primitives, but no unified host-side controller trait, conflict-vs-stale distinction, or declarative UI summary projection. |

## 2. Converged Host Contract (`moonframe_providers::window_agent::review`)

All reviewable targets now plug into one monotonic host-side controller:

```mermaid
stateDiagram-v2
    [*] --> Ready
    Ready --> Checking : prepare(ws) -> Send Job
    Checking --> Previewing : finish(ws, Checked) -> (ReviewSummary, Preview)
    Previewing --> Approved : approve(ws, current_source) -> ApprovedReview
    Approved --> Written : written() after commit_reviewed
    Written --> Loaded : loaded(ws) -> Option<Inverse>
    Ready --> Closed : reject() / error
    Checking --> Closed : reject() / stale
    Previewing --> Closed : reject() / Conflict / Stale
    Written --> Closed : load_failed() / stale
```

### Core Types

* **`ReviewAdapter`** (`window_agent/review.rs`): Pluggable host policy with
  associated types `Job: Send + 'static`, `Checked: Send + 'static`, `Preview`,
  and `Inverse`. Defines `prepare`, `finish`, `reject`, `approve`, `written`,
  `load_failed`, and `loaded`.
* **`ReviewController<A>`** (`window_agent/review.rs`): Enforces strict
  monotonic `ReviewStage` transitions, drops summaries and calls
  `adapter.reject()` on any terminal failure before approval, prevents double
  approval or premature reload attestation, and preserves access to the
  underlying adapter (e.g. `controller.adapter_mut().drain(ws)` for wire peers).
* **`ReviewError`** (`window_agent/review.rs`): Explicitly separates
  * `ReviewError::Conflict` — on-disk baseline bytes changed
    (`current_source != before`) before approval; zero disk write; notifies
    connected wire peer with receipt state `"conflict"`.
  * `ReviewError::Stale` — any live consumer or peer revision drifted during
    replay or review (even when the picked consumer's revision is unchanged);
    zero disk write; notifies connected wire peer with receipt state `"denied"`.
  * `ReviewError::Denied` — explicit rejection, peer disconnect before
    approval, or invalid stage transition; zero disk write.
  * `ReviewError::Missing`, `ReviewError::Unsupported`, `ReviewError::Limit`,
    `ReviewError::Capture(CaptureError)`.
* **`ApprovedReview`** (`window_agent/review.rs`): Single-use publication token
  carrying `ApprovedPatch`, `publish_owner` (e.g. `"component:conversation-list"`
  or `"explorer"`), and `undo: bool`, with `commit(root, wake)` delegating to
  `source_files::commit_reviewed`.
* **`ReviewBridge<S>`** (`window_agent/review/bridge.rs`): Reusable
  non-blocking wake-queue bridge over `WindowAgent::local_host` so native
  providers never block the UI thread and never duplicate channel/wake setup.

### Built-In Adapters (Zero App-Specific Rust Dispatch)

1. **`LayoutReviewAdapter`** (`window_agent/review/layout.rs`):
   * Wraps `LayoutSession` + declarative `ReviewCopy`.
   * Preserves `scope: "picked_layout"` and `action_permission: "none"` — zero
     conversation IDs, owner keys, component names, paths, or private row text
     on the wire.
   * Projects every mounted consumer's inert `Workspace` directly via
     `ReviewSummary::item_from_layout(tree, &feature, &copy)` and returns
     `LayoutPreviewViews` in capture order.
   * Distinguishes disk `Conflict` (reporting `"conflict"` to the wire receipt)
     from peer `Stale` (reporting `"denied"`), and returns `Option<LayoutGrant>`
     after verified reload for selective undo.
2. **`ThresholdReviewAdapter`** (`window_agent/review/threshold.rs`):
   * Wraps `ThresholdMode` (`Apply(ThresholdGrant)` or `Undo(ThresholdUndo)`)
     + independent `CaptureGrant`s + optional neighboring `with_width_samples(prop, widths)`
     + declarative `ReviewCopy`.
   * Checks both the unmounted base module and picked mount on `finish`,
     `approve`, and post-reload `loaded`, rejecting stale peer mutations, disk
     conflicts, and unverified reloads.
   * Returns `Option<ThresholdMode>` (`ThresholdMode::Undo`) after verified
     apply for selective undo ("undo the edit, not the work").
3. **`LocalReviewAdapter`** (`window_agent/review/local.rs`):
   * Wraps multi-consumer `LocalReview` with optional `.with_inert_subtree(key)`
     (Studio-style label preview or full inert views), conflict/stale checks,
     post-reload verification, and `LocalInverse`.

## 3. Declarative Review UI Contract (`window_agent/review/summary.rs`)

Instead of app-specific review builders, every adapter produces a
`ReviewSummary` from the node's declared `ui.width_decision` (`public_layout()`)
and host-authored `ReviewCopy` (`subject`, `items_title`, `shown_label`,
`hidden_label`, optional `note`):

* `ReviewSummary::to_data()` publishes:
  * `title`: `"Review change"` / `"Review undo"`
  * `message`: `"Minimum width for <subject> changes from <from> to <to> pt."`
  * `items_title`: host-declared heading (e.g. `"Checked sidebars"` or `"Checked widths"`)
  * `items`: list of `{ label = "<width> pt", detail = "<shown_label | hidden_label>" }`
  * `approve`: `"Approve change"` / `"Approve undo"`
  * `cancel`: `"Reject"`
  * `detail`: optional host note
  * `undo`: boolean
* `ReviewSummary::review_shell_luau()` provides one isolated Luau shell wrapping
  the shipped `app/components/confirm.luau` component (with `dialog.luau`), with
  zero access to live app providers and zero private IDs.
* `ReviewSummary::decision(ws)` reads the explicit `Some(true)` (`"confirm"`)
  or `Some(false)` (`"cancel"`) decision from the review shell's state.

## 4. Wire & Privacy Invariants for Track 2 and Future Apps

* **Untrusted wire contract unchanged**: `client.rs` and `client/` were not
  modified. Existing `client::inspect`, `client::propose`, `client::undo`, and
  `client::Proposal::outcome` work directly against `LayoutReviewAdapter`.
* **Receipt states**: Peers observe `"queued"`, `"denied"` (host reject or
  stale peer), `"conflict"` (disk baseline mismatch before approval),
  `"written"`, `"load_failed"`, or `"loaded"` (only after every granted
  consumer reloads with a fresh revision and exact written bytes).
* **No private disclosure**: Neither the wire transport nor the isolated review
  shell receives conversation IDs, filenames outside host-approved wording,
  component/module source bytes, filesystem paths, or live action handles.
* **Non-blocking main thread**: Window-thread calls (`prepare`, `finish`,
  `approve`, `loaded`, `drain`) perform zero file I/O, zero worker waits, and
  zero candidate Luau execution.

## 5. Verification

All runs used the isolated target directory
`CARGO_TARGET_DIR=/tmp/mf-v2-track1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2`:

| Check | Command | Result |
| --- | --- | --- |
| Provider `window_agent::` unit suite (incl. 5 new `review::tests`) | `cargo test --locked -p moonframe-providers window_agent::` | **102 passed**, 0 failed (3 release-timing ignored) in 2.12s |
| Provider integration tests (`palette_review`, `relay_transfer`, `window_client`) | `cargo test --locked -p moonframe-providers --test palette_review --test relay_transfer --test window_client` | **10 passed**, 0 failed (2 ignored) |
| Provider Clippy | `cargo clippy --locked -p moonframe-providers --tests -- -D warnings` | **Passed** (0 warnings) |
| Rune e2e (`clipped_and_stale_picks_are_rejected`, `relay_workload`, `private_layout_transfer`, `reusable_explorer_threshold_review`) | `cargo test --locked -p moonframe-rune --lib relay::` | **4 passed**, 0 failed in 1.43s |
| Rune Clippy | `cargo clippy --locked -p moonframe-rune --lib --tests -- -D warnings` | **Passed** (0 warnings) |
| GPUI e2e (`clipped_and_stale_picks_are_rejected`, `relay_workload`, `private_layout_transfer`, `reusable_explorer_threshold_review`) | `cargo test --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio --lib e2e::relay::` | **4 passed**, 0 failed in 4.80s |
| GPUI Clippy | `cargo clippy --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio --lib --tests -- -D warnings` | **Passed** (0 warnings) |
| Layout & sorting checks | `just check-file-size && just check-sorted` | **Passed** (all files <= 1,000 lines; all `keep-sorted` blocks sorted) |

### What Each Cross-Renderer E2E Proves

* **Relay (`private_layout_transfer`, GPUI & Rune)**: Populated 3-mount sidebar
  (`260 / 280 / 320 pt`) driven through `ReviewController<LayoutReviewAdapter>`
  and `ReviewSummary::review_shell_luau()` (`confirm.luau`) with zero
  conversation-ID disclosure (`scope: "picked_layout"`, `action_permission: "none"`):
  1. `reject` -> `ReviewError::Denied`, peer receipt `"denied"`, disk unchanged.
  2. `conflict` -> `ReviewError::Conflict`, peer receipt `"conflict"`, disk unchanged.
  3. `stale` -> remeasuring `sidebar#wide` while `sidebar` revision is unchanged
     produces `ReviewError::Stale`, peer receipt `"denied"`, disk unchanged.
  4. `apply` -> commits via `ApprovedReview::commit`, reloads, verifies all 3
     mounts and live geometry against inert previews, peer receipt `"loaded"`,
     issues single-use inverse `LayoutGrant`.
  5. `undo` -> fresh pick and review restores exact original bytes and geometry.
* **Explorer (`reusable_explorer_threshold_review`, GPUI & Rune)**: Framed
  Explorer (`239 pt` mount + unmounted base) driven through the exact same
  `ReviewController<ThresholdReviewAdapter>` and rendered `confirm.luau` dialog
  with neighboring width samples (`210 / 239 / 280 pt`):
  1. `reject` -> `ReviewError::Denied`, disk unchanged.
  2. `conflict` -> `ReviewError::Conflict`, disk unchanged.
  3. `stale` -> collapsing the unmounted `explorer` base peer while
     `explorer#files` revision is unchanged produces `ReviewError::Stale`,
     disk unchanged.
  4. `apply` -> commits, reloads, verifies `12 KB` becomes visible at `239 pt`,
     issues `ThresholdMode::Undo`.
  5. Later user work (`docs` and `tests` expanded, `docs/notes.txt` selected)
     followed by `undo` -> restores exact original `mods/explorer/main.luau`
     bytes, hides `12 KB`, and preserves both open folders and selection.

## 6. Wave 2: `live_studio` Convergence

Migrated `crates/moonframe/examples/live_studio/` (also mounted by
`crates/moonframe/src/studio_window.rs`) onto the converged framework review
layer with zero duplicated wake-queue or `LocalReview` plumbing:

* **`live_studio/review.rs`**: Replaced the hand-rolled `WindowAgent::local_host`
  channel/wake/timeout bridge (`Wake`, `Callback`, `sync_channel`,
  `Reviewer::call`), manual `ws.component_revision` / `ws.capture_component` /
  `LocalReview::prepare` staging, and direct `commit_reviewed` call with
  `ReviewBridge<Option<ReviewController<LocalReviewAdapter>>>` and
  `ApprovedReview::commit`. Preserves `"studio-label"` inert subtree
  validation, row preservation checks, sample-drift refusal, disk conflict
  detection (`ReviewError::Conflict`), and `written()` stage tracking.
* **`live_studio/host.rs`**: Replaced hard-coded `files: History` /
  `inbox: History` fields and the `match msg["app"].as_str()` switch with a
  declarative `TargetGrant` table (`BTreeMap<&'static str, TargetSlot>`) paired
  with per-target `ReviewCopy` and `Studio::with_targets(...)`.
* **`live_studio/edit.rs`**: Added narrow `Spec::minimum()` and
  `Spec::feature()` accessors for `LocalReviewAdapter`.
* **`studio_window.rs`**: Uses the converged `review::connect` and
  `host::Studio::new` directly with no bespoke Studio review hooks remaining.

### Wave 2 Verification (`/tmp/mf-v2-track1`)

| Check | Command | Result |
| --- | --- | --- |
| Rune `live_studio` tests | `cargo test --locked -p moonframe-rune --example live_studio` | **20 passed**, 0 failed in 3.06s |
| Rune `live_studio` Clippy | `cargo clippy --locked -p moonframe-rune --example live_studio --tests -- -D warnings` | **Passed** (0 warnings) |
| GPUI `live_studio` tests | `cargo test --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio --example live_studio` | **20 passed**, 0 failed in 3.06s |
| GPUI `live_studio` Clippy | `cargo clippy --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio --example live_studio --tests -- -D warnings` | **Passed** (0 warnings) |
| GPUI `studio_window.rs` (`capture`) check | `cargo check --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio,capture --lib --tests` | **Passed** (0 errors; note: `clippy --features capture` flags pre-existing `wrong_self_convention` in Track 2's `examples/live_explorer/window.rs:70`, untouched here) |
| Provider `window_agent::review::` tests + Clippy | `cargo test --locked -p moonframe-providers window_agent::review:: && cargo clippy --locked -p moonframe-providers --tests -- -D warnings` | **5 passed**, 0 failed in 0.09s; **0 warnings** |
| Layout & sorting checks | `just check-file-size && just check-sorted` | **Passed** |
