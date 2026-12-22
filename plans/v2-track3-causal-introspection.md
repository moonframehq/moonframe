# V2 Track 3 · Deep Causal Introspection (Bounds, Styles, Causes)

## Goal

Close the primary remaining architectural gap from the [seven v2 recommendations](framework-progress.md#seven-recommendations-revisited) — **causal introspection ("Why does it look this way?")** — by replacing hard-coded `unknown` placeholders in `explain` with real, revision-bound facts observed on demand across **moonframe-core**, **GPUI**, and **Rune**, while preserving strict honesty for genuinely unobserved facts and zero per-frame overhead when inspection is off.

---

## 1. Pre-Change Audit: Reported vs. `unknown`

| Surface | Previously reported | Previously `unknown` or missing |
| --- | --- | --- |
| `moonframe-core` `workspace/explain.rs` (`explain_row`, `explain_action`) | `selected`, `disabled`, `source_line`, `display_sites`, `reads`, `declared.classes`, `declared.selection`, `declared.layout`, `declared.action`, `declared.availability_input`, single formatted `draw_cause` string, single `last_event` | Always emitted `["winning_style", "allocated_bounds", "presentation"]` in `unknown`; no structured `ViewCause` kind, no revision-bound update/draw ancestry, no `drawn_input` provider revisions. |
| `moonframe-core` `pick_report.rs` | Element label, owner, source line, ancestor labels, GPUI `drawn` rect, click/input sends, `ViewContext`, public `width_reason` | `inspector_action` returned `None` for semantic controls lacking `has_public_layout()` unless a capture picker was armed; no clip/occlusion summary, no winning style provenance, no cause/revision summary. |
| `moonframe-core` `view_access.rs` & `node/` | `view_tree`, `view_actions`, `query_action`, `semantic_projection`, `LayoutHit` (private width-decision stacks only) | No revision-bound causal query uniting node style provenance, renderer geometry, and cause ancestry; no unified `Node::style_part` / `style_look` / `style_states` helpers. |
| GPUI `crates/moonframe/src/inspect/` | `Placed { bounds, visible, corners, path, crumb }`, `aim::lineage`, `layout_at` (rejects clipped rows) | `visible` clip rect was never surfaced to `explain` or `PickReport`; no occlusion check against later-painted elements; no descendant label clip detection; no `explain_at` / `explain_layout_at` binding. |
| Rune `crates/moonframe-rune/src/inspect.rs` | `Crumb`, `layout_at` (rejects clipped rows), `answer_pick` via `pick_report_with_action` without `drawn` or `inside` | `ElementInfo` (`rect`, `visible`, `opacity`, `exiting`, `focused`) was never converted into an observed layout report; no occlusion or label-clip detection; no `causal_at` / `causal_layout_at`. |

---

## 2. Architecture

```mermaid
flowchart LR
    P["Point / Pick in GPUI or Rune"] --> O["Renderer LayoutObservation\n(bounds, visible, clip edges,\nocclusion, label_clipped, focus)"]
    P --> R["Exact draw revision +\nSemanticAction or LayoutHit"]
    O --> E["Workspace::explain_causal /\nexplain_causal_hit (on demand)"]
    R --> E
    E --> S["StyleProvenance\n(component -> mod -> stylesheet\n-> inline -> prop + inheritance)"]
    E --> C["CauseProvenance\n(ViewCause, view_history ancestry,\nProviderRevision dependencies)"]
    E --> U["Strict unknown reconciliation\n(always preserves presentation)"]
    E --> D["CausalExplanation\n(.data() v2 + PickReport summary)"]
```

### Module Layout (Strictly Within Owned Paths)

- **`crates/moonframe-core/src/node/style_provenance.rs`** (re-exported via `node.rs`):
  - Adds `Node::style_part`, `Node::style_look`, and `Node::style_states`.
  - Replays the exact precedence order of `Stylesheet::resolve_in` on demand (never during hot frames and without modifying `style.rs`):
    1. `Part` rules, then each `.class` rule in element order, each across `Component` -> `Mod` -> `Stylesheet` tiers and resting -> `:selected` -> `:<named_state>` -> `:focus` -> `:disabled`.
    2. Element inline `look.style` (`StyleTier::Inline`).
    3. Element-level props (`StyleTier::Prop`, e.g. `prop.tone`, `prop.weight`, `prop.size`, `prop.padding`, `prop.gap`, `prop.surface`, `prop.border`, `prop.variant`, `prop.width`, `prop.height`).
    4. Same-owner ancestor inheritance strictly for the four documented inheritable properties (`color`, `size`, `line_height`, `font`), marked `inherited = true`.
  - Records `:hover` and `.ancestor:hover <target>` rules separately in `hover_rules` without claiming hover is active.
  - Isolates class probes via an unused `Part` from `Part::NAMES` so class rules do not collide with part rules.
- **`crates/moonframe-core/src/node/causal.rs`** & **`crates/moonframe-core/src/node/causal_query.rs`**:
  - Defines `LayoutObservation`, `CauseStep`, `ProviderDependency`, `CauseProvenance`, and `CausalExplanation` (v2 structured `Data` + pick report `summary_lines`).
  - Adds `Workspace::explain_causal`, `Workspace::explain_causal_hit`, and `Workspace::explain_causal_node`, all bound to `slot.action_revision(owner)` and returning `Stale` immediately on any revision mismatch.
  - Adds `LayoutHit::owner`, `LayoutHit::revision`, and `LayoutHit::resolve_with_ancestors` in `node/layout_hit.rs`, plus `Workspace::semantic_node_with_ancestors` in `view_access.rs`.
- **`crates/moonframe-core/src/pick_report.rs`**:
  - Adds `Workspace::pick_report_causal` and routes `pick_report_with_action` through it (keeping `PickReport<'a>` struct fields backwards-compatible with unowned callers).
  - Updates `Workspace::inspector_action` so any semantic control stamped during active inspection retains its draw revision `(action_revision, SemanticAction)` without requiring an armed `CapturePicker` or `has_public_layout()`, while preserving all capture-picker authorization checks.
- **GPUI (`crates/moonframe/src/inspect/causal.rs`, mounted from `aim.rs`)**:
  - `observe_placed_at` derives `LayoutObservation` from GPUI's `Placed` list: allocated `bounds`, clipped `visible` rect, clipped edges (`left`/`top`/`right`/`bottom`), later-painted non-descendant occlusion (`occluded` / `occluded_by`), and descendant text label clipping (`label_clipped`).
  - Exposes `Inspector::observe_placed`, `Inspector::explain_at`, `Inspector::explain_layout_at`, and `Inspector::report_causal`.
  - Mounted via `#[path = "causal.rs"] mod causal;` in `aim.rs` so unowned `inspect.rs` requires zero changes.
- **Rune (`crates/moonframe-rune/src/inspect.rs`)**:
  - `Ui::observe_element` derives `LayoutObservation` from Rune's `ElementInfo`: `rect`, `visible`, clipped edges, `opacity`, `exiting`, `focused`, later-element surface occlusion (ignoring transparent flex wrappers, exiting/invisible elements, and `"inspect-layer"`), and descendant label clipping (`role == "text"` / `text.is_some()` / `STACK_LABEL`).
  - Exposes `Ui::causal_at` and `Ui::causal_layout_at` (probing underneath `"inspect-layer"` when armed), and routes `answer_pick` through `pick_report_causal`.

---

## 3. Strict Honesty & Privacy Boundaries

| Fact | When resolved (removed from `unknown`) | When kept in `unknown` |
| --- | --- | --- |
| `winning_style` | Node has a style `Part` or property winners resolved via cascade | Structural nodes without a style part/winners |
| `allocated_bounds` | Renderer supplied a `LayoutObservation` bound to the current revision | Core-only calls (`layout = None`) |
| `focus_state` | Renderer exposed unambiguous focus (Rune `ElementInfo::focused`, GPUI `Placed::focused` for unfocused windows, non-focusable nodes, and uniquely matched `ui.input`) | Ambiguous focusable control without direct handle observation |
| `hover_state` | — (pointer hover not asserted on static snapshot) | Whenever matched `:hover` or `.a:hover .b` rules exist |
| `update_ancestry` | `Workspace::trace_view(owner, true)` recorded history samples | Tracing disabled (`history_recorded == false`) |
| `presentation` | **Never** (physical display scanout/presentation is unobserved) | **Always** |

**Privacy redaction (`include_private == false`):**
- Only public allowlisted classes (`selected`, `tree-row`, `tree-selected`, `tree-ignored`) appear in `classes`; private class selectors are redacted to `".<private>"` (preserving tier and pseudo-state such as `".<private>:selected"`).
- Private `ViewCause::App { key, revision }` key names are redacted (retaining only built-in `app` keys and `"files"`).
- `occluded_by` is redacted to `"<private>"`.
- Neither mode serializes state values, message bodies, or input text.

---

## 4. Performance & Zero Inspection-Off Overhead

When inspection is off:
- **Core**: `style.rs` is untouched; `style_provenance.rs`, `causal.rs`, and `causal_query.rs` are pure on-demand functions never invoked during `Workspace::send`, `set_host`, or view rendering.
- **GPUI**: `Inspector::recording()` is `false`, so `Inspector::sink()` returns `None` and `Node::draw` takes the direct `draw_lifted` path with zero `Crumb` / `Tracked` / `Placed` allocations.
- **Rune**: `inspecting.asker.is_none() && !inspecting.layout_tracking` short-circuits `Painter::node` with zero crumb allocations.

### Before / After Release Micro-Benchmarks

Run back to back on the same macOS host in `--release` (`CARGO_TARGET_DIR=/tmp/mf-v2-track3`, `CARGO_INCREMENTAL=0`, `CARGO_BUILD_JOBS=2`):

| Benchmark | Before (baseline) | After (Track 3) | Delta |
| --- | ---: | ---: | ---: |
| `style_resolve_cost` · starter stylesheet | 180.8 ns/el | 184.7 ns/el | +2.1% (noise; `style.rs` unchanged) |
| `style_resolve_cost` · with hovered-ancestor rules | 222.9 ns/el | 229.0 ns/el | +2.7% (noise) |
| `style_resolve_cost` · layered 250 hovered rules | 16.3 µs/el | 16.6 µs/el | +1.8% |
| `style_resolve_cost` · layered 1,000 hovered rules | 66.0 µs/el | 66.2 µs/el | +0.3% |
| `style_resolve_cost` · layered 4,000 hovered rules | 292.9 µs/el | 297.3 µs/el | +1.5% |
| `explain_input_cost` · `draw` (`opt_in = false`, 64-sample median) | 136.19 µs | 136.96 µs | +0.6% (inspection-off neutral) |
| `explain_input_cost` · `query_explain` (`opt_in = false`, median) | 12.25 µs | 12.10 µs | -1.2% |
| `explain_input_cost` · `draw` (`opt_in = true`, 64-sample median) | 167.23 µs | 169.38 µs | +1.3% |
| `causal_introspection_bench` · inspection-off 64-row update | — | 222.66 µs/update | baseline for 64-row list |
| `causal_introspection_bench` · on-demand `explain_causal` | — | **55.87 µs/query** | **0.056 ms** (0.67% of 8.33 ms frame) |

---

## 5. Verification

- **Core (`moonframe-core`)**:
  - `node::causal_tests`: full cascade precedence (`component < mod < stylesheet < inline < prop`), pseudo-state ordering (`:selected`, `:focus`, `:disabled`), same-owner inheritable property propagation vs. non-inheritable exclusion, privacy redaction, `trace_view` + `ProviderRevision` ancestry, stale revision rejection, and `LayoutHit` causal explanation.
  - `pick_report::tests`: `pick_report_causal` output and unauthorized reader boundary.
  - Regression suites: `view_access` (26/26), `workspace::explain` (14/14), `workspace::capture`, and all integration tests (`command_palette`, `explain_input_cost`, `explain_inputs`, `explain_width`, `patterns`, `relay_runtime`).
- **GPUI (`moonframe`)**:
  - `inspect::aim::causal::tests`: clipped row + clipped descendant label + later-painted overlay occlusion + `.tree-row:selected` winning style + `update` ancestry + stale revision rejection + private clipped `LayoutHit` (`explain_layout_at`).
  - Regression suites: `inspect::` (14/14) and `e2e::inspect_context` (5/5).
- **Rune (`moonframe-rune`)**:
  - `inspect::tests`: real headless `rune::Runtime<Ui>` window testing inspection-off zero-crumb neutrality, clipped row (200 px allocated -> 90 px visible, `clipped_edges: ["right"]`), clipped label, overlay occlusion, `.tree-row:selected` style winners, `focused = Some(false)` resolving `focus_state`, `update` ancestry, stale rejection, and `causal_layout_at` on a private clipped row.
  - Regression suite: `tests::guard_visibility` (1/1).
- **Checks**: `just check-file-size` (all files <= 1,000 lines) and `just check-sorted` both pass.

---

## 6. Wave 2 · Closing the Three Follow-Up Seams

All three follow-up seams identified in Wave 1 are now implemented and verified:

1. **Window-agent protocol (`crates/moonframe-providers/src/window_agent/actions.rs`, `actions/causal.rs`)**:
   - Added `WindowAgent::with_causal_inspection(self)` (advertises `"causal_inspection": true` in `describe` and routes `explain` through `Workspace::explain_causal` with `include_private = false`) and `WindowAgent::attach_layout(revision, target, LayoutObservation)` (strictly revision- and target-bound; cleared on `release()`).
   - Preserves 100% backward compatibility with legacy `.with_inspection()` callers (including exact v1 `explain_row` equality in `tests/picked.rs`) and integrates end-to-end with `client::inspect` + `Inspection::causal_summary()` (`version: 2`, `observed.winning_style`, `observed.cause`, `observed.allocated_bounds`, reconciled `unknown`, strict privacy redaction).
   - Verified with all 104 `moonframe-providers` `window_agent::` tests, including `actions::causal::tests::causal_explain_rpc_returns_v1_compatible_causal_fields_and_redacts_private_data`.
2. **GPUI `focus_state` on `Placed` (`crates/moonframe/src/inspect.rs`, `inspect/causal.rs`)**:
   - Added `FocusKind` (`None`, `Input { owner, to, change, submit, blur }`, `Other`) on `Crumb` and `focused: Option<bool>` on `Placed`, populated in `Tracked::prepaint` (only while `Inspector::recording()` is true — zero cost when inspection is off).
   - Added `Inspector::sync_focus` for `MainWindow`-nested windows, duplicate-input disambiguation in `observe_placed_at` (never guesses between identical inputs), and wired `report_for` through `pick_report_causal`.
   - Verified on a live GPUI window (`gpui_placed_resolves_focus_state_on_live_window_inputs_and_rows`): unfocused windows and non-focusable rows resolve `focused = Some(false)`, focused `ui.input` resolves `focused = Some(true)` with `input:focus` style provenance, and `"focus_state"` is removed from `unknown` (15/15 `inspect::` and 5/5 `e2e::inspect_context` tests pass).
3. **Interactive Rune `answer_pick` `LayoutObservation` (`crates/moonframe-rune/src/inspect.rs`)**:
   - Added `Ui::capture_pick_observation` / `capture_pick_observation_at`, `Ui::answer_pick_with_observation`, and `Ui::take_last_pick_observation`.
   - When an observation is captured from `Runtime::elements()` during pick settlement, `answer_pick` populates `PickReport.drawn`, passes `Some(&obs)` to `pick_report_causal`, attaches redacted `layout` data to the `app/inspect` reply when `may_read_context` allows, and stores the observation for hosts forwarding into `WindowAgent::attach_layout`.
   - Verified with a live interactive Rune `inspect_for` -> click -> `capture_pick_observation` -> `settle_pick` -> `answer_pick` test (`rune_interactive_answer_pick_attaches_layout_observation_to_report_and_host`, 3/3 `inspect::tests` + `tests::guard_visibility` pass).
