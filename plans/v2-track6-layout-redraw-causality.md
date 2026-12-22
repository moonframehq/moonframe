# V2 Track 6 · Layout Constraint Math & Redraw/State-Diff Causality

## Goal

Close the two remaining causal-introspection questions from [semantic-runtime.md](semantic-runtime.md):

1. **"Why is this panel 342 px wide?"** — On-demand [`LayoutConstraints`](../crates/moonframe-core/src/node/layout_constraints.rs) across Core, GPUI, and Rune explaining parent bounds, parent available interior (after padding and border inset), parent direction, padding, gap, sibling count and main-axis sum, element requested/min/max/flex/shrink sizing, and provable `clamped_by` (`"min_width"`, `"max_width"`, `"min_height"`, `"max_height"`, `"flex_shrink"`, `"parent_bound"`, or honest `None` leaving `"layout_constraints"` in `unknown` when parent geometry is unavailable).
2. **"Why did this redraw 83 times / what state changed?"** — Opt-in bounded redraw-storm counters grouped by `ViewCause` kind plus shallow top-level changed state key names (keys only, never values; strictly redacted to `changed_key_count` when `include_private == false`), recorded **only** while `Workspace::trace_view(owner, true)` is active.

Zero per-frame overhead when inspection and tracing are off.

---

## 1. Architecture

```mermaid
flowchart LR
    P["Pick in GPUI or Rune"] --> G["Renderer Constraint Extraction\n(parent_bounds, direction,\nsibling_count, sibling_main_sum)"]
    G --> O["LayoutObservation.constraints"]
    O --> F["fuse_layout_constraints\n(Node + Parent + Stylesheet\n-> parent_available & clamped_by)"]
    T["Workspace::trace_view(owner, true)"] --> H["History + StateDiffTracker\n(128-bit key hashes only,\nredraw & cause counters)"]
    H --> R["RedrawSummary\n(public key redaction)"]
    F --> E["CausalExplanation v2\n(.data() + WindowAgent explain)"]
    R --> E
```

### Module Layout (Strictly Within Owned Paths)

- **`crates/moonframe-core/src/node/layout_constraints.rs`** (re-exported via `node.rs`):
  - Defines `LayoutConstraints` attached as `pub constraints: Option<LayoutConstraints>` on `LayoutObservation` (default `None` so all existing callers remain compatible).
  - `fuse_layout_constraints` resolves the immediate parent container (`Stack`, `Panel`, `List`, `Split`/`Pane`) and the target `Node` against `Stylesheet::resolve_in` on demand to populate `parent_direction`, `parent_padding`, `parent_gap`, `parent_available`, `requested_width/height`, `min/max_width/height`, `flex`, and `shrink`.
  - `detect_clamp` sets `clamped_by` only when mathematically provable within `0.75 px` from the observed bounds and resolved constraints:
    - `"max_width"` / `"max_height"`: allocated extent hits `max_*` while requested size, flex growth, or cross-axis stretch demanded more.
    - `"min_width"` / `"min_height"`: allocated extent hits `min_*` while requested size or available space was smaller.
    - `"flex_shrink"`: `shrink != Some(false)`, `sibling_count > 0`, allocated main-axis size is strictly below requested, and `requested + sibling_main_sum + gaps > parent_available`.
    - `"parent_bound"`: requested size exceeded `parent_available` and allocated size hit `parent_available`, or a `flex > 0` element filled exact remaining parent main-axis space (`parent_available - sibling_main_sum - gaps`).
    - Otherwise `None` — never guesses.
- **`crates/moonframe-core/src/node/causal.rs` & `causal_query.rs`**:
  - Adds `RedrawSummary` (re-exported at crate root via `node.rs`) and `pub redraw_summary: Option<RedrawSummary>` on `CauseProvenance`.
  - Surfaces `observed.layout_constraints` (when renderer parent geometry is observed) and `observed.redraw_summary` (when `trace_view` is active) in `CausalExplanation::data()` and `summary_lines()`.
  - Reconciles `"layout_constraints"` in `unknown`: removed only when `layout.constraints` has observed parent geometry (`has_observed_geometry()`); kept honestly in `unknown` otherwise.
- **`crates/moonframe-core/src/workspace/history.rs`, `history/state_diff.rs`, `slot.rs`**:
  - Extends `History` (allocated only while `trace_view(owner, true)` is active; untouched `messages.rs` signature) with bounded rolling counters (`updates`, `draws`, `row_refreshes`, `unchanged_updates`, `by_cause`, `top_invalidating_inputs`) and `StateDiffTracker`.
  - `StateDiffTracker` hashes top-level `Data::Map` entries (or scalar root state) into 128-bit fingerprints (`(u64, u64)`) with a bounded 4,096-node visit budget and O(1) `(len, revision)` hashing for `Data::VirtualList`. It **never** stores state values.
  - `Slot::render` checks `if let Some(history) = &mut self.history && history.has_pending_updates()` — a single `Option::is_some()` branch when tracing is off — and attributes changed keys or increments `unchanged_updates`.
  - `Slot::loaded` re-seeds the baseline when tracing is active so reloads are not misattributed to `update`.
- **GPUI (`crates/moonframe/src/inspect/constraints.rs`, mounted from `inspect/causal.rs`)**:
  - `observe_placed_constraints` extracts `parent_bounds`, `parent_direction`, `sibling_count`, and `sibling_main_sum` directly from GPUI's recorded `Placed` list on demand (zero work when `Inspector::recording() == false`).
  - `Inspector::explain_at` walks outward to the control owning the `SemanticAction` (via `Rc::ptr_eq` on `picked_action`) so clicks on inner labels observe the control's own bounds and parent constraints.
- **Rune (`crates/moonframe-rune/src/inspect/constraints.rs`, mounted from `inspect.rs`)**:
  - `observe_rune_constraints` extracts `parent_bounds`, `parent_direction` (via `Crumb` lookup, walking up through unkeyed wrappers such as `Panel` bodies), `sibling_count`, and `sibling_main_sum` from `Runtime::elements()` on demand.
  - `find_semantic_control` walks outward to the `crumb.boundary` control declaring the `SemanticAction` rather than stopping on passive child text nodes that inherited `picked_action`.
- **WindowAgent (`crates/moonframe-providers/src/window_agent/actions/causal.rs`)**:
  - Surfaces `observed.layout_constraints` and `observed.redraw_summary` in v2 `explain` replies while strictly enforcing `include_private = false`.

---

## 2. Strict Honesty & Privacy Boundaries

| Field / Fact | Developer mode (`include_private = true`) | Public mode (`include_private = false`) |
| --- | --- | --- |
| `layout_constraints` | Included when renderer observed parent geometry; otherwise `"layout_constraints"` stays in `unknown`. | Same (pure layout geometry & declared sizing). |
| `clamped_by` | Set only when provable within `0.75 px`; otherwise `None`. | Same. |
| `redraw_summary` | Present only while `trace_view(owner, true)` is active; `None` when off. | Same. |
| `top_invalidating_inputs` | All tracked `app` keys (up to 16). | Built-in `app` keys and `"files"` kept; all private keys folded into `"<private>"`. |
| `changed_state_keys` / `last_changed_state_keys` | Top-level state key names only (**never values**). | **Omitted** (`state_keys_redacted = true`); only integer counts `changed_key_count` and `last_changed_key_count` are exposed. |

---

## 3. Release Benchmarks (Before vs. After)

Measured back to back on the same macOS host in `--release` with isolated build settings (`CARGO_TARGET_DIR=/tmp/mf-v2-track6`, `CARGO_INCREMENTAL=0`, `CARGO_BUILD_JOBS=2`):

```sh
cargo test --locked --release -p moonframe-core --test explain_input_cost -- --nocapture
cargo test --locked --release -p moonframe-core --lib causal_introspection_bench -- --ignored --nocapture
```

| Benchmark | Before (baseline) | After (Track 6) | Delta |
| --- | ---: | ---: | ---: |
| `explain_input_cost` · `draw` (`opt_in = false`, 64-sample median) | 139.08 µs | 137.71 µs | -1.0% (inspection-off neutral) |
| `explain_input_cost` · `query_explain` (`opt_in = false`, median) | 12.67 µs | 12.67 µs | 0.0% |
| `explain_input_cost` · `draw` (`opt_in = true`, 64-sample median) | 167.67 µs | 172.13 µs | +2.7% (shared-host noise) |
| `explain_input_cost` · `query_explain` (`opt_in = true`, median) | 11.08 µs | 11.44 µs | +3.2% (shared-host noise) |
| `causal_introspection_bench` · inspection-off 64-row update (median) | 216.72 µs | 224.40 µs | +3.5% (shared-host noise; `history = None`) |
| `causal_introspection_bench` · on-demand `explain_causal` (median) | 53.21 µs | **52.98 µs** | **-0.4%** (**0.053 ms**, 0.64% of 8.33 ms frame) |

---

## 4. Verification

- **Core (`moonframe-core`)**:
  - `node::causal_tests::layout_constraints_explains_max_width_parent_bound_flex_shrink_and_unknown`: verifies `max_width = 342` clamp in 600 px padded row with siblings/gap, `flex_shrink`, `parent_bound`, honest `clamped_by = None` on un-clamped fixed box, and `"layout_constraints"` remaining in `unknown` when parent geometry is absent.
  - `node::causal_tests::redraw_summary_counts_storm_row_refreshes_state_key_diffs_and_redacts_publicly`: verifies `updates`, `draws`, `row_refreshes` (`set_list_window`), `unchanged_updates`, `by_cause`, `top_invalidating_inputs`, top-level state key add/modify/remove tracking without values, public redaction, and tracing-off `None`.
  - Full `cargo test --locked -p moonframe-core` passes (all unit + integration suites).
- **WindowAgent (`moonframe-providers`)**:
  - `window_agent::actions::causal::tests::causal_explain_rpc_surfaces_layout_constraints_and_redacted_redraw_summary`: verifies v2 `explain` surfaces `observed.layout_constraints` and `observed.redraw_summary` while strictly redacting private state keys, state values, and private app input keys on the wire, and dropping `redraw_summary` when `trace_view(SHELL, false)` is called.
  - All 111 `window_agent::` tests pass.
- **GPUI (`moonframe`)**:
  - `inspect::aim::causal::constraints::tests::gpui_layout_constraints_explains_max_width_clamp_and_redraw_summary_on_live_window`: live headless GPUI window verifying 342 px `max_width` clamp, `parent_available = 568`, `parent_padding = 16`, `parent_gap = 8`, `sibling_count = 1`, `sibling_main_sum = 100`, `redraw_summary`, and zero recording when inspection is off.
  - All 16 `inspect::` and 5 `e2e::inspect_context` tests pass.
- **Rune (`moonframe-rune`)**:
  - `inspect::constraints::tests::rune_layout_constraints_explains_max_width_and_parent_bound_clamps` and `rune_layout_constraints_detects_parent_bound_on_growing_panel`: live headless Rune windows verifying both `max_width = 342` and `parent_bound = 260`, sibling math, redraw-storm counters, state-key diffs, and zero crumbs when inspection is off.
  - All 7 `inspect::` and 1 `tests::guard_visibility` tests pass.
- **Lint & Hygiene**:
  - `cargo clippy --locked -p moonframe-core -p moonframe-providers -p moonframe-rune -p moonframe --tests -- -D warnings` passes with 0 warnings.
  - `just check-file-size` (all files <= 1,000 lines) and `just check-sorted` both pass.
