# V2 Track 8 · General Reviewed Edits (`PatchReviewAdapter`), Universal `ui.action`, Cross-Platform Commit & Roadmap Sync

18 December 2026 · Branch `v2/unified-agent-causality-coldstart` (base `c8c7d74b`)

## 1. General Safe Luau Edits (`PatchReviewAdapter`)

Extended Moonframe's reusable review layer beyond `width_decision` thresholds and fixed site choices so any host-authorized, bounded Luau edit runs through the same monotonic `ReviewController<A>` lifecycle and declarative `confirm.luau` shell.

### Files
- [`crates/moonframe-providers/src/window_agent/proposal/patch.rs`](../crates/moonframe-providers/src/window_agent/proposal/patch.rs) (re-exported via [`proposal.rs`](../crates/moonframe-providers/src/window_agent/proposal.rs))
- [`crates/moonframe-providers/src/window_agent/review/patch.rs`](../crates/moonframe-providers/src/window_agent/review/patch.rs) (re-exported via [`review.rs`](../crates/moonframe-providers/src/window_agent/review.rs))

### Design
- **`PatchTarget`**: Supports both workspace modules (`PatchTarget::Module { name }` → `mods/<name>/main.luau`) and shared component libraries (`PatchTarget::Component { name }` → `components/<name>.luau`).
- **`PatchOp`**:
  - `PatchOp::Span { range, replacement }`: UTF-8 boundary-checked byte-span replacement bounded by `MAX_SOURCE`.
  - `PatchOp::Anchor { anchor, replacement }`: Unique exact-substring replacement (rejects missing matches with `Missing` and ambiguous `>= 2` matches with `Denied`).
  - `PatchOp::Property { anchor, property, value }`: Bounded Luau table property/style-rule edit on a unique single-line anchor — updates an existing top-level key (handling nested `{...}`, `(...)`, `[...]`, and quoted strings) or inserts the key cleanly before the closing `}`.
- **`PatchGrant` & Multi-Consumer Isolated Pre-Flight**:
  - Shared components prepare through `LocalReview::prepare` (`Workspace::prepare_component_change`) across every loaded consumer (up to 16).
  - Modules prepare through `Workspace::prepare_threshold_change(..., (0, 0), &evidence)` across the base module and optional mounted instance, enforcing exact `candidate.interface() == self.interface` compatibility, full Luau parse/compile & strict evaluation, unchanged reads/state/props, view budget limits, and passive `InertView` projection off the UI thread.
- **`PatchReviewAdapter` (`impl ReviewAdapter`)**:
  - Plugs directly into `ReviewController<PatchReviewAdapter>` with a declarative `ReviewSummary` compatible with `confirm.luau` (leaking zero private identifiers, paths, or source bytes).
  - Enforces: reject → 0 disk writes and `Closed` stage; disk byte drift → `ReviewError::Conflict`; peer revision drift → `ReviewError::Stale`; syntax/strict-eval errors → worker rejection with 0 disk writes; approve → `ApprovedReview::commit`; verified reload across every consumer → single-use inverse `PatchGrant` for byte-exact selective undo preserving post-apply live state.

## 2. Single-Declaration `ui.declare_action` Across Menus, Shortcuts, Buttons & Semantic Dispatch

Bridged `ui.declare_action` targets (`{ action, id }`) into both GPUI and Rune menu dispatch so one Luau declaration drives button/toolbar clicks, keyboard shortcuts, menu bar items, accessibility, and `WindowAgent` semantic dispatch with a single shared availability guard.

### Files
- [`crates/moonframe/src/app/menu.rs`](../crates/moonframe/src/app/menu.rs) (GPUI)
- [`crates/moonframe-rune/src/menus.rs`](../crates/moonframe-rune/src/menus.rs) (Rune)
- [`app/main.luau`](../app/main.luau), [`app/mods/explorer/main.luau`](../app/mods/explorer/main.luau), [`app/mods/devtools/main.luau`](../app/mods/devtools/main.luau)

### Design
- **Host menu availability bridge (GPUI & Rune)**: Added `declared_action_target` and `semantic_menu_available` in both `crates/moonframe/src/app/menu.rs` and `crates/moonframe-rune/src/menus.rs`. Whenever a shell menu item or menu shortcut carries an exact `{ action, id }` target, both hosts check the target owner's live `Workspace::view_actions` catalog before dispatching and refuse execution (`Some(false)`) when the declared action is disabled, ambiguous, or unsupported.
- **Shipped app wiring**:
  - `app/main.luau`: Declares `shell.toggle_left`, `shell.toggle_bottom`, and `shell.toggle_right` via `ui.declare_action`, binding toolbar controls (`action.row(...)`), shell `View` menu items + shortcuts (`secondary-b`, `secondary-j`, `secondary-shift-b`), and `update` (retaining legacy string compatibility), plus `View` menu items routing `explorer.toggle_root` (`to = "explorer"`) and `devtools.save` (`to = "devtools"`).
  - `app/mods/explorer/main.luau`: Declares `explorer.toggle_root` via `ui.declare_action` bound to the root header row (`toggle_root.row(files.available, ...)`), `View` menu dispatch, `update`, and `WindowAgent`.
  - `app/mods/devtools/main.luau`: Wires mod-level `keys = { ["secondary-s"] = save.target }` alongside the existing `save.button`, editor `keys`, shell `View` menu item, and `WindowAgent` semantic action, all sharing `save.available(file)`.

## 3. Cross-Platform Reviewed Commit (`#[cfg(windows)]`)

### Files
- [`crates/moonframe-providers/src/source_files/commit.rs`](../crates/moonframe-providers/src/source_files/commit.rs)
- [`crates/moonframe-providers/src/source_files/commit/windows.rs`](../crates/moonframe-providers/src/source_files/commit/windows.rs)

### Design
- Leaves the Unix descriptor-relative `rustix` path in `commit.rs` completely untouched under `#[cfg(any(target_os = "macos", target_os = "linux"))]`.
- Adds a zero-`unsafe` Windows implementation (`commit/windows.rs`, compiled under `#[cfg(any(windows, test))]` so its state machine and path validator also run under `cargo test` and `clippy` on macOS/Linux):
  - Walks every path component from root through the target module/component directory, rejecting `..`, `.`, `.git` (case-insensitive), symlinks, and Windows reparse points (`FILE_ATTRIBUTE_REPARSE_POINT` / `FILE_FLAG_OPEN_REPARSE_POINT`).
  - Pins owner validity, temp-root containment, installed-bundle exclusion, and `ApprovedPatch::source()` canonical match.
  - Stages candidate bytes in a fresh private `.devtools` directory with `create_new(true)`.
  - Re-verifies path, private directory presence (catching moved/recreated module directories), and staged candidate bytes; moves target aside to `private/previous`; verifies displaced bytes match the exact reviewed baseline; publishes via atomic no-replace `fs::hard_link` + unlink so a competing writer is never overwritten; rolls back exclusively on conflict, returning `CommitError::Recovery` with `previous` preserved if a competitor claimed the slot.
- **Integration activation note** (strict disjoint ownership kept `source_files.rs` and other test files outside Track 8 untouched): When converging tracks, enable `commit::run` on Windows by widening `#[cfg(any(target_os = "macos", target_os = "linux"))]` to include `target_os = "windows"` in `crates/moonframe-providers/src/source_files.rs` (lines 6, 71, 73) and updating `REVIEWED_WRITES` in `crates/moonframe-providers/src/window_agent/tests.rs`, `crates/moonframe-providers/src/window_agent/review/tests.rs`, and `crates/moonframe/examples/live_explorer/tests.rs`.

## 4. Roadmap Sync (`plans/framework-progress.md`)

Prepended a post-PR #455 & PRs #459–#464 status update section to [`plans/framework-progress.md`](framework-progress.md) summarizing all four merged v2 tracks, Desktop 01–06, and updated scorecards for the four demonstration conditions and seven recommendations without deleting any historical evidence.

## 5. Verification

All Rust builds used isolated `CARGO_TARGET_DIR=/tmp/mf-v2-track8 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2`.

| Check | Result |
| --- | --- |
| `cargo test --locked -p moonframe-providers --lib -- window_agent:: source_files::` | **138 passed, 0 failed** (3 ignored; includes 4 `proposal::patch`, 2 `review::patch`, and 7 `source_files::commit::windows` unit tests) |
| `cargo clippy --locked -p moonframe-providers --all-targets -- -D warnings` | **Passed** (0 warnings) |
| `cargo test --locked -p moonframe --lib -- app::menu::tests e2e::menu_checks` | **3 passed, 0 failed** |
| `cargo test --locked -p moonframe-rune --lib -- menus::tests tests::save::` | **12 passed, 0 failed** (4 ignored) |
| `cargo test --locked -p moonframe-core --lib -- view_access::tests::save:: tests::semantic:: tests::app_panes::` | **22 passed, 0 failed** (1 ignored) |
| `just types` | **Passed** (`ok: types in app`) |
| `just check-file-size` | **Passed** (all owned files <= 924 lines) |
| `just check-sorted` | **Passed** (`All keep-sorted regions are sorted.`) |
