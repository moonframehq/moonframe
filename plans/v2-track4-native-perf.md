# V2 Track 4: Native Focus/AX Parity & Physical-Mac 120 Hz Proof

18 December 2026 · Base commit `d93be7a4` (`main`, post-PR #440) · `rustc 1.100.1 (20ddd0171 2026-11-25)`

This report closes the native desktop quality and physical-display performance gaps tracked in [framework-progress.md](framework-progress.md), [transfer-native.md](transfer-native.md), [visible-native.md](visible-native.md), and [reader-present.md](reader-present.md).

## Summary of Changes

1. **Rune post-review focus return ([leaves.rs](../crates/moonframe-rune/src/render/leaves.rs), [review_focus.rs](../crates/moonframe-rune/src/tests/focus_keys/review_focus.rs)):**
   - **Root cause:** In GPUI, `gpui_kit::component::button::Button` calls `window.prevent_default()` on mouse down so clicking a `ui.button` does not steal or clear keyboard focus from an active text input. In Rune, `Painter::button` emitted `.on_press_tx(...)` without `.preserve_focus_on_press(true)`, so clicking `Reject`, `Approve`, or `Undo` blurred the active draft `ui.input` and forced an extra click to resume typing (`plans/transfer-native.md`).
   - **Fix:** Applied `.preserve_focus_on_press(true)` to `ui.button` in `crates/moonframe-rune/src/render/leaves.rs`. Clicking empty background or another text field still blurs normally.
   - **Regression test:** Added `tests::focus_keys::review_focus::review_decisions_and_reload_keep_draft_focus_for_immediate_typing` verifying `bc` → click `Reject` → type `d` (`bcd`) → click `Approve` + real component file edit & watcher reload → type `g` (`bcdg`) → click `Undo` + restore component & watcher reload → type `b` (`bcdgb`) → click background blurs draft.
2. **GPUI OS-level macOS Accessibility focus & multiline AX parity ([accessibility.rs](../crates/moonframe/src/input/accessibility.rs), [input.rs](../crates/moonframe/src/input.rs), [main_window.rs](../crates/moonframe/src/app/main_window.rs), [secret_input.rs](../crates/moonframe/src/e2e/secret_input.rs)):**
   - **Root cause A (`AXFocusedUIElement` returned `AXWindow`):** `gpui_platform_macos` adds `GPUIView` as a subview of `NSWindow.contentView` and sets `GPUIView` as `firstResponder`, whereas `accesskit_macos::SubclassingAdapter::for_window` dynamically subclasses `window.contentView` (`AccessKitSubclassOfNSView`). When macOS queried `kAXFocusedUIElementAttribute` on `AXApplication` or `AXSystemWide`, AppKit called `[firstResponder accessibilityFocusedUIElement]` on `GPUIView`, which lacked an override and fell back to `AXWindow`.
   - **Root cause B (multiline inputs absent from AX tree):** `Editor::sync_line` matched only `Editor::Line`, never calling `set_accessibility` on `Editor::Lines` (`TextareaState`), `Editor::Code`, or `Editor::Prose`.
   - **Fix:** Installed a one-time `accessibilityFocusedUIElement` forwarder on `GPUIView` via `class_addMethod` (invoked from `MainWindow::new`), forwarding to `contentView` only when `contentView` is an `AccessKitSubclassOf*` instance and falling back to `super` (`NSView`) otherwise so native embedded first responders (`WKWebView`, etc.) remain untouched. Extended `Editor::sync_accessibility` to expose `Role::MultilineTextInput` (`AXTextArea`) with label, placeholder, and value exposure across `Lines`, `Code`, and `Prose`.
   - **Tests:** Added headless GPUI test `e2e::secret_input::multiline_input_exposes_accessible_role_name_value_and_focus` (all 4 tests in `e2e::secret_input` pass) and verified end-to-end on real macOS windows via `scripts/explorer/physical-bench/run_ax_check.py`.

## Live macOS Accessibility, Keyboard & Dead-Key IME Verification

Measured directly on this physical Mac (`AXIsProcessTrusted() == true`, `CGPreflightPostEventAccess() == true`, `USInternational-PC` layout) against real visible release windows via [run_ax_check.py](../scripts/explorer/physical-bench/run_ax_check.py) and [ax_focus_probe.swift](../scripts/explorer/physical-bench/ax_focus_probe.swift).

| Check | GPUI Before (`visible-native.md` / `transfer-native.md`) | GPUI After (`3ca7d128…`) | Rune Before (`transfer-native.md`) | Rune After (`e2f06aa1…`) |
| --- | --- | --- | --- | --- |
| Search click `AXFocusedUIElement` (System & App) | `AXWindow` / `AXWindow` | **`AXTextField` / `AXTextField`** (`focused=true`) | `AXTextField` / `AXTextField` | **`AXTextField` / `AXTextField`** (`focused=true`) |
| Search type `b` (`AXValue`, `AXSelectedTextRange`) | `b`, `[1, 0]` (`AXWindow` focus) | **`b`, `[1, 0]`, `AXTextField` focus** | `b`, `[1, 0]` | **`b`, `[1, 0]`, `AXTextField` focus** |
| Real macOS dead-key IME (`Option+E`, `E` → `é`) | `AXWindow` focus | **`bé`, `[2, 0]`, `AXTextField` focus** | `bé` | **`bé`, `[2, 0]`, `AXTextField` focus** |
| Multiline draft in AX tree + System/App focus | Absent from AX tree (`AXWindow`) | **`AXTextArea` / `AXTextArea`** (`Write a reply`, `focused=true`) | `AXTextArea` / `AXTextArea` | **`AXTextArea` / `AXTextArea`** (`focused=true`) |
| Draft `bc` → click `Reject` → type `d` (no refocus click) | `bc` → `bcd` | **`bc` → `bcd`** (`AXTextArea` focus, `[3, 0]`) | **`bc` → `bc`** (focus lost, `-25212`) | **`bc` → `bcd`** (`AXTextArea` focus, `[3, 0]`) |
| Click `Approve` + component reload → type `g` (no click) | `bcd` → `bcdg` | **`bcd` → `bcdg`** (`AXTextArea`, y: `318 → 348.5`) | **focus lost (`-25212`)** | **`bcd` → `bcdg`** (`AXTextArea`, y: `229 → 260`) |
| Click `Undo` + restore reload → type `b` (no click) | `bcdg` → `bcdgb` | **`bcdg` → `bcdgb`** (`AXTextArea`, y: `348.5 → 318`) | **focus lost (`-25212`)** | **`bcdg` → `bcdgb`** (`AXTextArea`, y: `260 → 229`) |

## Hardware, Environment & Release Binary Digests

| Field | Value |
| --- | --- |
| Machine | MacBook Pro (`Mac16,5`), Apple M4 Max |
| CPU / GPU / RAM | 16 cores (12 Performance + 4 Efficiency) · 40-core GPU (Metal 4) · 64.0 GB |
| OS | macOS 27.0.1 (`Build 26A434`, `arm64`) |
| Displays (both awake via `caffeinate -d -u`) | Display 1 (built-in Liquid Retina XDR): `3456×2234` @ **120.0 Hz** · Display 3 (Studio Display XDR): `3840×2160` @ **120.0 Hz** |
| Concurrent load during bench | Load average `10.0–17.0` on 16 cores (sibling agent tracks active) |
| GPUI release binary (`moonframe-gpui`) | SHA-256 `3ca7d1286409f478fba9d69007caf08c6d9b467e005e73307cc2694f7e1fbbcb` |
| GPUI release + profiler (`moonframe-gpui-profiler`) | SHA-256 `6e60f8033e8f3701b38da627d725b4ffb38f20da87e054a21312523c9e8643a9` |
| Rune release binary (`moonframe-rune`) | SHA-256 `e2f06aa1c5dc82ae1d59114ae1513112893367b0478d93c182a015b691267e61` |

## Physical-Mac 120 Hz Performance Proof

Measured with [present_probe.m](../scripts/explorer/physical-bench/present_probe.m) (zero-blit `CAMetalLayer`/`MTLDrawable.presentedTime` interposer leaving `framebufferOnly` untouched) and [run_physical_bench.py](../scripts/explorer/physical-bench/run_physical_bench.py).

### 1. Cold Start Time vs `<100 ms` Goal (`50 ms` Stretch)

Minimal single-mod Luau app (`--no-user`, fresh isolated state directory per trial). On macOS, drawable #1 typically commits before WindowServer maps the window (`presentedTime == 0.0`); `first_present_ms` records the first drawable with a real positive hardware `MTLDrawable.presentedTime > 0` (seq 2 on GPUI, seq 3 on Rune).

| Backend & Pass | Metric | n | min | p50 | p95 | p99 | max | Goal (`<100 ms`) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| **Rune** (pass 1, load ~11–14) | Spawn → first `nextDrawable` | 7 | 153.53 ms | **164.83 ms** | 191.90 ms | 196.38 ms | 197.49 ms | Miss (1.65×) |
| **Rune** (pass 1) | Spawn → first `commit` | 7 | 154.76 ms | **166.02 ms** | 193.21 ms | 197.65 ms | 198.76 ms | Miss (1.66×) |
| **Rune** (pass 2, load ~14–17) | Spawn → first `nextDrawable` | 9 | 170.78 ms | **186.62 ms** | 222.35 ms | 229.85 ms | 231.73 ms | Miss (1.87×) |
| **Rune** (pass 2) | Spawn → first `commit` | 9 | 172.09 ms | **187.93 ms** | 229.71 ms | 240.46 ms | 243.15 ms | Miss (1.88×) |
| **Rune** (pass 2) | Spawn → first positive `presentedTime` (seq 3) | 9 | 301.29 ms | **338.05 ms** | 413.46 ms | 415.37 ms | 415.85 ms | Miss (3.38×) |
| **GPUI** (pass 1, load ~11–14) | Spawn → first `nextDrawable` | 7 | 312.55 ms | **344.37 ms** | 389.89 ms | 398.57 ms | 400.75 ms | Miss (3.44×) |
| **GPUI** (pass 1) | Spawn → first `commit` | 7 | 313.04 ms | **344.81 ms** | 390.36 ms | 399.04 ms | 401.21 ms | Miss (3.45×) |
| **GPUI** (pass 2, load ~14–17) | Spawn → first `nextDrawable` | 9 | 367.13 ms | **388.41 ms** | 451.78 ms | 479.02 ms | 485.83 ms | Miss (3.88×) |
| **GPUI** (pass 2) | Spawn → first `commit` | 9 | 367.84 ms | **388.88 ms** | 452.27 ms | 479.53 ms | 486.34 ms | Miss (3.89×) |
| **GPUI** (pass 2) | Spawn → first positive `presentedTime` (seq 2) | 9 | 438.94 ms | **458.00 ms** | 531.74 ms | 554.94 ms | 560.74 ms | Miss (4.58×) |

**Verdict:** Both release renderers miss the `<100 ms` cold-start target on physical hardware even on a minimal mod (Rune is ~2.1× faster than GPUI to first GPU commit at ~166 ms vs ~345 ms). Most launch wall time precedes the first frame acquisition (`nextDrawable` to `commit` is `<1.3 ms` on both backends).

### 2. Real `MTLDrawable.presentedTime` & 120 Hz Hardware Scanout Cadence

In the earlier VM study ([reader-present.md](reader-present.md)), **0 of 732** drawables returned a positive `presentedTime`. On this physical Apple M4 Max, **100% of on-screen drawables** return real positive `MTLDrawable.presentedTime` timestamps locked to exact **8.333 ms (120.000 Hz)** hardware scanout ticks.

| Workload (2.5 s active `ui.icon { "loader", spin = true }` + launch trials) | Positive `presentedTime` | Zero (pre-map / teardown) | `commit → presentedTime` p50 / p95 / p99 | Inter-present `Δt` min / p50 / p95 |
| --- | ---: | ---: | --- | --- |
| **GPUI** active 120 Hz spinner | **144** | 2 | **21.992 ms** / 32.348 ms / 39.789 ms | **8.333 ms / 8.333 ms** / 33.333 ms |
| **GPUI** cold-start on-screen frames (9 trials) | **9** | 9 (pre-map seq 1) | **18.752 ms** / 19.271 ms / 19.278 ms | — |
| **Rune** active 120 Hz spinner | **39** | 2 | **27.996 ms** / 36.387 ms / 41.569 ms | **8.333 ms / 8.333 ms** / 269.167 ms |
| **Rune** cold-start on-screen frames (9 trials) | **69** | 18 (pre-map seq 1–2) | **19.725 ms** / 28.011 ms / 28.342 ms | — |

Raw sample from `idle-rune/present.log` confirming sub-microsecond 120.000 Hz hardware scanout spacing:
- seq 35 → 36: `890905108399750 − 890905100066417 = 8,333,333 ns` (**8.3333 ms**)
- seq 36 → 37: `890905116733167 − 890905108399750 = 8,333,417 ns` (**8.3334 ms**)
- seq 37 → 38: `890905125066459 − 890905116733167 = 8,333,292 ns` (**8.3333 ms**)

### 3. `tabbench --foreground` Against 8.33 ms (120 Hz)

10 live terminal tabs (`moonframe-gpui-profiler`), display refresh reported directly by GPUI as **`8.33 ms` (120 Hz)**. Two back-to-back runs (Run 1: load `13.7 → 11.2`; Run 2: load `17.0 → 13.5`):

| Phase | Switches | Frames | FPS | Over 8.33 ms | Work p50 / p95 / p99 / max (ms) | Shown p50 / p95 / p99 / max (ms) | CPU |
| --- | ---: | ---: | ---: | ---: | --- | --- | ---: |
| `open` (Run 2) | — | 73 | 12.5 | **0 (0.0%)** | 0.53 / 1.10 / 3.87 / 3.87 | 6.74 / 9.16 / 11.82 / 11.82 | 8.2% |
| `idle` (Run 2) | — | 1 | 0.2 | **0 (0.0%)** | 0.80 / 0.80 / 0.80 / 0.80 | 7.16 / 7.16 / 7.16 / 7.16 | 0.5% |
| `flood` (Run 2) | — | 2 | 0.5 | **0 (0.0%)** | 0.43 / 1.03 / 1.03 / 1.03 | 8.04 / 20.14 / 20.14 / 20.14 | 0.2% |
| `colors` (Run 2) | — | 2 | 0.5 | **0 (0.0%)** | 0.46 / 0.67 / 0.67 / 0.67 | 1.73 / 8.08 / 8.08 / 8.08 | 0.5% |
| `switch-250ms` (Run 2) | 32 | 64 | 7.8 | **0 (0.0%)** | 0.53 / 0.73 / 0.93 / 0.93 | 7.90 / 8.29 / 8.99 / 8.99 | 1.7% |
| `switch-33ms` (Run 2) | 243 | 486 | 59.2 | **0 (0.0%)** | **0.48 / 0.58 / 0.69 / 0.72** | **8.10 / 8.30 / 8.38 / 8.55** | 9.7% |
| `switch-33ms` (Run 1) | 243 | 486 | 59.2 | **0 (0.0%)** | **0.49 / 0.58 / 0.64 / 1.23** | **8.07 / 8.30 / 8.40 / 8.64** | 9.8% |

**Verdict:** **0 / 628 frames** (Run 2) and **0 / 632 frames** (Run 1) exceeded 8.33 ms. Under 30 Hz tab switching across 10 busy terminals (`switch-33ms`), main-thread frame work stays at **0.48 ms p50 / 0.69 ms p99** (12× headroom below 8.33 ms), and dirty-to-present latency lands right on a single 120 Hz refresh (**8.10 ms p50 / 8.38 ms p99**).

### 4. Idle Redraw Count (`0` Idle Frames Goal)

| Workload | Settle / Measured | Idle Acquires / Frames | Over 8.33 ms | Notes |
| --- | --- | ---: | ---: | --- |
| **GPUI minimal app** (pass 1) | 3.0 s / 6.0 s | **0 acquires / 0 presents** | 0 | Strictly 0 idle frames (2 launch frames total) |
| **Rune minimal app** (pass 1) | 3.0 s / 6.0 s | **0 acquires / 0 presents** | 0 | Strictly 0 idle frames after 38 launch/settle frames |
| **GPUI full starter `app`** (`idlebench --foreground`) | 4.0 s / 6.4 s | 3 frames (0.5 fps, 3.2% CPU) | 0 | Starter's background providers (clock/usage/git) wake ~0.5 Hz; `work` p99 `3.93 ms`, 0 slow frames |

*(Note: In pass 2, an external desktop focus transition during the 6 s window caused 1 GPUI teardown frame and 17 Rune transition frames; pass 1 ran undisturbed and confirmed strictly `0` idle frames on both minimal windows.)*

## Verification Commands & Reproducibility

```sh
export CARGO_TARGET_DIR=/tmp/mf-v2-track4 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2

# Unit & headless regression tests
cargo test --locked -p moonframe-rune --lib tests::focus_keys
cargo test --locked -p moonframe-rune --lib tests::button_access
cargo test --locked -p moonframe-rune --lib a_field_takes_focus
cargo test --locked -p moonframe-rune --lib tests::fields
cargo test --locked -p moonframe --lib e2e::secret_input

# Live physical-Mac AX, dead-key IME & post-review focus parity check
python3 -B scripts/explorer/physical-bench/run_ax_check.py \
  --gpui /tmp/mf-v2-track4/bins/moonframe-gpui \
  --rune /tmp/mf-v2-track4/bins/moonframe-rune

# Physical-Mac 120 Hz Metal presentation, cold-start, idle, tabbench & idlebench
python3 -B scripts/explorer/physical-bench/run_physical_bench.py \
  --gpui /tmp/mf-v2-track4/bins/moonframe-gpui \
  --gpui-profiler /tmp/mf-v2-track4/bins/moonframe-gpui-profiler \
  --rune /tmp/mf-v2-track4/bins/moonframe-rune \
  --trials 9 --idle-seconds 6
```
