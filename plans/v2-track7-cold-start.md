# V2 Track 7: Cold-Start Latency (`<100 ms` Target) & Physical-Mac Re-Bench

18 December 2026 · Branch `v2/unified-agent-causality-coldstart` (base `main` `c8c7d74b`) · `rustc 1.100.1 (20ddd0171 2026-11-25)`

Track 4 ([v2-track4-native-perf.md](v2-track4-native-perf.md)) established steady-state 120 Hz performance (`0` frames over 8.33 ms) and `0` idle redraws on minimal windows, but both release backends missed the `<100 ms` cold-start target on physical hardware (~166 ms Rune, ~345 ms GPUI to first GPU commit). Track 7 adds an opt-in monotonic startup stage profiler correlated with Metal's `CAMetalLayer::nextDrawable` / `commit` / `MTLDrawable.presentedTime` probe, cuts the largest Moonframe-owned startup bottlenecks across both backends, re-measures baseline vs. optimized builds back-to-back on physical Apple Silicon hardware, and adds an automated two-window stall independence benchmark.

## Summary of Changes

1. **Zero-overhead opt-in startup profiler (`MOONFRAME_STARTUP_LOG=1`):**
   - Added [startup.rs](../crates/moonframe-core/src/perf/startup.rs) (exposed via [perf.rs](../crates/moonframe-core/src/perf.rs)): checks `MOONFRAME_STARTUP_LOG` once via `OnceLock<bool>` so production runs with the env var unset execute a single relaxed load and emit zero I/O or formatting.
   - Instrumented key startup milestones in [load.rs](../crates/moonframe-core/src/workspace/load.rs), [fonts.rs](../crates/moonframe/src/app/fonts.rs), [entries.rs](../crates/moonframe/src/app/entries.rs), [main_window.rs](../crates/moonframe/src/app/main_window.rs), and [lib.rs](../crates/moonframe-rune/src/lib.rs).
   - Extended [present_probe.m](../scripts/explorer/physical-bench/present_probe.m) with a `wall` monotonic-to-wall calibration anchor and per-`CAMetalLayer` `layer_id` tagging (field `b` of `acquire`, preserving full compatibility with [run_physical_bench.py](../scripts/explorer/physical-bench/run_physical_bench.py)).
   - Added [startup_profile.py](../scripts/explorer/physical-bench/startup_profile.py) to correlate Rust startup stages with Metal `acquire` / `commit` / `presentedTime` on a shared `CLOCK_UPTIME_RAW` clock and run interleaved back-to-back baseline vs. optimized comparisons with `MOONFRAME_STARTUP_LOG` unset.
2. **Parallel component metadata catalogue ([parallel_meta.rs](../crates/moonframe-core/src/workspace/load/parallel_meta.rs), [load.rs](../crates/moonframe-core/src/workspace/load.rs)):**
   - **Measured bottleneck:** On the starter `app/` (248 components in `app/components/*.luau`), `Library::catalogue_without_previews` ran serially on one thread, taking **61.33 ms** on startup before the window opened (shared by both GPUI and Rune, and by every hosted app standing on the toolbox).
   - **Fix:** Parallelized metadata-only catalogue evaluation (`title`, `tab`, `styles`) across up to 8 scoped worker threads when `components >= 24`, keeping exact `BTreeMap` order, error messages, OOM retry semantics, and installing compiled bytecode chunks back into the main thread's `CachedChunk` cache to warm subsequent shell/mod imports.
   - **Result:** Cut `workspace_catalogue` from **61.33 ms → 19.07 ms** (GPUI starter) / **38.01 ms** under heavy concurrent build load (Rune starter), saving **~40–60 ms** on starter `app/` cold start across both backends.
3. **GPUI CoreText single-family fast path + caching ([fonts.rs](../crates/moonframe/src/app/fonts.rs)):**
   - **Measured bottleneck:** `CTFontManagerCopyAvailableFontFamilyNames()` enumerates all 472 installed font families on this Mac in **44.75 ms**, and `fonts::default_mono` `.join()`ed the background thread synchronously on the main thread during `MoonframeApp::new`.
   - **Fix:** Added a macOS CoreText descriptor lookup (`CTFontDescriptorCreateWithNameAndSize` + `CTFontDescriptorCreateMatchingFontDescriptor` + `kCTFontFamilyNameAttribute` verification) for the preferred `"JetBrainsMono Nerd Font Mono"` family (**4.14–5.38 ms**, ~10× faster, falling back to full enumeration only when absent) and cached the result in `OnceLock<Option<String>>` so subsequent windows pay `0.00 ms`.
   - **Result:** The background lookup now finishes long before `MoonframeApp::new` runs; `gpui_fonts_mono_start → gpui_fonts_mono_done` measures **0.047–0.072 ms** (zero main-thread wait), cutting **21.8–37.1 ms** off GPUI minimal cold start.
4. **GPUI launch entry reconciliation skip ([entries.rs](../crates/moonframe/src/app/entries.rs)):**
   - **Measured bottleneck:** `entries::listen` unconditionally fired a launch notification that called `app.reload_packages(cx)` on every startup, triggering redundant `folders.roots()` filesystem walks even when no external entries changed between workspace load and listener registration.
   - **Fix:** Registered `entries.on_change` first and tagged the initial launch reconcile separately (`Notice::Initial` vs. `Notice::Changed`), skipping `reload_packages` when `workspace.roots().external_entries()` already matches `entries.snapshot()`.
5. **Rune zero-allocation RGBA decoding & non-blocking startup icon preload ([theme.rs](../crates/moonframe-rune/src/theme.rs), [icons.rs](../crates/moonframe-rune/src/icons.rs), [lib.rs](../crates/moonframe-rune/src/lib.rs)):**
   - Replaced `hex(&format!("#{value:08x}"))` in `theme::rgba` with direct bit-shift channel extraction + `rune::color::srgb_decode` (zero heap allocations per styled color lookup, verified bit-exact by unit test).
   - Moved `icons::load_app_folders` in live launches onto a background thread (`"load-app-icons"`) so disk reads and XML validation overlap with Rune's AppKit/Metal initialization instead of blocking before `App::new().run()`, waking the window via `attach_startup_waker` only if icons finish late and changed (`--snap` stays synchronous so headless captures never race).
6. **Two-window stall independence benchmark ([two_window_stall.py](../scripts/explorer/physical-bench/two_window_stall.py)):**
   - Launches a single Moonframe process with two OS windows (Window A driven by a live ~80 Hz `fast` process provider + spinner; Window B opened via `app:window` driven by a `stalled` process provider that publishes `seq=1`, blocks silently for 1.60 s, then resumes with `seq=2`) and verifies both per-`CAMetalLayer` Metal presentation cadence and Luau view-render cadence.

## Hardware, Environment & Binary Digests

| Field | Value |
| --- | --- |
| Machine | MacBook Pro (`Mac16,5`), Apple M4 Max |
| CPU / RAM | 16 cores (12 Performance + 4 Efficiency) · 64.0 GB |
| OS | macOS 27.0.1 (`Build 26A434`, `arm64`) |
| Displays (`caffeinate -d -u`) | Display 1 (built-in): `3456×2234` @ **120.0 Hz** · Display 3 (external): `5120×2880` @ **120.04 Hz** |
| Concurrent load during bench | Heavy sibling-track build load (`load_avg` 21–100 on 16 cores); mitigated via trial-by-trial interleaved baseline/opt execution |
| Baseline GPUI (`c8c7d74b`) | `/tmp/mf-v2-track7/baseline/moonframe-gpui` · SHA-256 `ed1f0593e86cfa88d4484d314551cfc8c66d3874f3c82775813f597798f140e5` |
| Optimized GPUI | `/tmp/mf-v2-track7/opt/moonframe-gpui` · SHA-256 `abe6cf58d5b79ed6c2d58163c6be5bc06ade42f4052ff6b83eebb6fb7ee3a5d1` |
| Optimized GPUI + profiler | `/tmp/mf-v2-track7/opt/moonframe-gpui-profiler` · SHA-256 `1deee008d2e6027ea97150203805f66d4802c47181dfa1d17deecf8d47ccd245` |
| Baseline Rune (`c8c7d74b`) | `/tmp/mf-v2-track7/baseline/moonframe-rune` · SHA-256 `4117b4874b16f176f6749d921a306f4a53eaf6b47c1490da16a1480837e3d254` |
| Optimized Rune | `/tmp/mf-v2-track7/opt/moonframe-rune` · SHA-256 `908a07f87acae5c73124224b12ce32ccd848a0bc2e217c8d5096f1a1f2977b52` |

## Pre-`nextDrawable` Startup Waterfall (`MOONFRAME_STARTUP_LOG=1`)

Correlated on `CLOCK_UPTIME_RAW` via `startup_profile.py`. Every stage shows median elapsed time from `spawn` (`p50`) and incremental cost (`Δp50`).

### Rune Waterfall (Minimal vs. Starter `app/`, `--no-user`)

| Stage | Minimal (`n=7`, calm, pre-opt) p50 / Δp50 | Starter (`n=5`, calm, pre-opt) p50 / Δp50 | Starter (`n=9`, opt, load ~30) p50 / Δp50 | Notes |
| --- | ---: | ---: | ---: | --- |
| `probe_init` | 10.66 / +10.66 ms | 12.21 / +12.21 ms | 13.06 / +13.06 ms | Kernel `exec` + `dyld` (97 MB binary) |
| `rune_ui_open_start` | 11.40 / +0.74 ms | 13.00 / +0.79 ms | 13.81 / +0.75 ms | `main()` + CLI + `Backends::for_app` |
| `workspace_load_start` | 16.05 / +4.65 ms | 17.99 / +5.00 ms | 20.95 / +7.15 ms | `Workspace::open_for_window` locale/ICU init |
| `workspace_style_words` | 17.27 / +1.22 ms | 19.31 / +1.31 ms | 22.91 / +1.96 ms | `style.luau` + `Words::read` |
| `workspace_sources` | 17.30 / +0.04 ms | 34.21 / **+14.91 ms** | 49.72 / +26.81 ms | `Library::read` (248 files, 1.75 MB, serial in `component.rs`) |
| `workspace_catalogue` | 17.33 / +0.03 ms | 95.54 / **+61.33 ms** | 87.73 / **+38.01 ms** | Parallelized (`min 26.1 ms` under load; **19.07 ms** on GPUI starter) |
| `workspace_shell` | 17.60 / +0.24 ms | 96.55 / +0.96 ms | 89.17 / +1.39 ms | `main.luau` compile & `init` |
| `workspace_mods_instances` | 17.62 / +0.03 ms | 107.24 / +10.69 ms | 101.68 / +12.51 ms | 16 starter mods in `app/mods/` |
| `workspace_load_done` | 17.71 / +0.09 ms | 110.40 / +3.16 ms | 105.13 / +3.45 ms | `settle()` + `report_entries()` |
| `rune_icons_start → done` | 17.76 / +0.05 ms | 110.50 / +0.10 ms | 105.24 / +0.11 ms | Non-blocking background preload |
| `rune_ui_open_done` | 17.80 / +0.04 ms | 110.74 / +0.24 ms | 105.49 / +0.25 ms | Hands off to `rune::App::new()...run()` |
| `first_acquire` (`nextDrawable`) | **134.64 / +116.85 ms** | **256.80 / +146.06 ms** | 272.27 / +166.79 ms | `winit` NSApplication + window + Rune Metal device/metallib + `setup()` |
| `rune_first_poll` + `first_view` | 134.89 / +0.25 ms | 259.28 / +2.48 ms | 274.83 / +2.56 ms | First `poll()` + `view()` |
| `first_commit` | **136.00 / +1.11 ms** | **261.31 / +2.03 ms** | 276.95 / +2.12 ms | First Metal command buffer commit |
| `first_positive_present` | — (locked) | — (locked) | **483.51 / +206.56 ms** | First hardware `MTLDrawable.presentedTime > 0` |

### GPUI Waterfall (Optimized, Minimal vs. Starter `app/`, `--no-user`, `n=9`)

| Stage | Minimal (load ~81, locked) p50 / Δp50 | Minimal (unlocked, load ~96) p50 / Δp50 | Starter `app/` (load ~74, locked) p50 / Δp50 | Starter `app/` (unlocked, load ~75) p50 / Δp50 | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| `probe_init` | 11.80 / +11.80 ms | 13.01 / +13.01 ms | 11.65 / +11.65 ms | 12.70 / +12.70 ms | Kernel `exec` + `dyld` (52 MB binary) |
| `gpui_app_ready` | 74.44 / **+62.64 ms** | 108.11 / **+95.10 ms** | 76.03 / +64.38 ms | 107.84 / +95.14 ms | `gpui_kit::application().run()` AppKit/Metal init |
| `workspace_load_start` | 89.36 / +14.91 ms | 125.43 / +17.32 ms | 90.96 / +14.93 ms | 124.17 / +16.33 ms | `gpui_kit::init(cx)` + menus + `Backends::for_app` |
| `workspace_sources` | 90.63 / +0.05 ms | 126.64 / +0.04 ms | 98.31 / +6.18 ms | 141.46 / +16.01 ms | 0 vs. 248 component files |
| `workspace_catalogue` | 90.66 / +0.03 ms | 126.67 / +0.03 ms | 117.38 / **+19.07 ms** | 162.75 / **+21.29 ms** | Parallel metadata catalogue (was ~61 ms serial) |
| `workspace_load_done` | 91.09 / +0.43 ms | 127.05 / +0.38 ms | 130.37 / +12.99 ms | 177.80 / +15.05 ms | Shell + 16 mods + `settle()` |
| `gpui_hub_installed` | 94.20 / +3.12 ms | 130.11 / +3.06 ms | 135.24 / +4.87 ms | 183.90 / +6.10 ms | `Hub::install` (providers + listeners) |
| `gpui_fonts_mono_start` | 154.49 / **+60.28 ms** | 194.31 / **+64.20 ms** | 186.34 / +51.11 ms | 229.43 / +45.54 ms | `opening::window` → `NSWindow` + Metal surface |
| `gpui_fonts_mono_done` | 154.56 / **+0.07 ms** | 194.37 / **+0.06 ms** | 186.39 / **+0.05 ms** | 229.49 / **+0.05 ms** | Fast-path CoreText lookup finished before `MoonframeApp::new` |
| `gpui_window_open` | 157.00 / +2.44 ms | 196.27 / +1.90 ms | 192.15 / +5.76 ms | 239.98 / +10.49 ms | Rest of `MoonframeApp::new` (`apply_theme`, `forward`) |
| `gpui_first_view` | 157.13 / +0.13 ms | 196.40 / +0.14 ms | 192.28 / +0.13 ms | 240.12 / +0.14 ms | `MainWindow::render` |
| `first_acquire` (`nextDrawable`) | 245.99 / **+88.86 ms** | 339.33 / **+142.93 ms** | 275.54 / **+83.26 ms** | 366.83 / **+126.71 ms** | First-frame text shaping / glyph atlas / Metal shaders |
| `first_commit` | **246.47 / +0.47 ms** | **339.85 / +0.52 ms** | **276.06 / +0.52 ms** | **367.33 / +0.50 ms** | First Metal command buffer commit |
| `first_positive_present` | — (locked) | **394.26 / +54.41 ms** | — (locked) | **472.70 / +105.37 ms** | First hardware `MTLDrawable.presentedTime > 0` |

## Back-to-Back Physical-Mac Cold-Start Comparison (`n = 9`, Interleaved)

All runs below executed baseline (`c8c7d74b`) and optimized release binaries **interleaved trial-by-trial** (`base[i]`, `opt[i]`) with `MOONFRAME_STARTUP_LOG` **unset** (proving zero opt-in profiler overhead).

| Backend & Workload | Metric | Baseline p50 (min / p95 / p99) | Optimized p50 (min / p95 / p99) | Δp50 (ms) | Δp50 (%) |
| --- | --- | --- | --- | ---: | ---: |
| **GPUI minimal** (load ~82, locked, `n=9`) | `first_acquire` | 279.47 (273.30 / 314.10 / 327.40) | **242.40** (238.40 / 254.37 / 256.52) | **-37.06 ms** | **-13.26%** |
| **GPUI minimal** (load ~82, locked, `n=9`) | `first_commit` | 279.99 (273.81 / 314.63 / 327.92) | **242.95** (238.88 / 255.19 / 257.52) | **-37.04 ms** | **-13.23%** |
| **GPUI minimal** (unlocked, load ~96, `n=9`) | `first_commit` | 360.06 (336.91 / 405.66 / 418.07) | **338.26** (320.88 / 362.35 / 371.29) | **-21.80 ms** | **-6.05%** |
| **GPUI minimal** (unlocked, load ~96, `n=9`) | `first_positive_present` | 426.49 (392.71 / 454.43 / 462.79) | **398.15** (384.52 / 421.55 / 429.57) | **-28.34 ms** | **-6.64%** |
| **GPUI starter `app/`** (load ~74, locked, `n=9`) | `first_acquire` | 333.71 (328.08 / 354.20 / 357.71) | **274.01** (265.85 / 320.36 / 327.24) | **-59.70 ms** | **-17.89%** |
| **GPUI starter `app/`** (load ~74, locked, `n=9`) | `first_commit` | 334.24 (328.55 / 354.69 / 358.18) | **274.48** (266.39 / 320.92 / 327.74) | **-59.75 ms** | **-17.88%** |
| **GPUI starter `app/`** (unlocked, load ~75, `n=9`) | `first_commit` | 433.69 (374.28 / 476.10 / 482.10) | **383.87** (339.60 / 411.44 / 414.53) | **-49.82 ms** | **-11.49%** |
| **GPUI starter `app/`** (unlocked, load ~75, `n=7`) | `first_positive_present` | 509.89 (486.40 / 599.93 / 622.78) | **485.92** (438.22 / 514.23 / 515.52) | **-23.97 ms** | **-4.70%** |
| **Rune starter `app/`** (unlocked, load ~30, `n=9`) | `first_acquire` | 308.32 (280.53 / 362.93 / 368.31) | **267.61** (240.86 / 282.94 / 283.40) | **-40.71 ms** | **-13.20%** |
| **Rune starter `app/`** (unlocked, load ~30, `n=9`) | `first_commit` | 314.26 (284.99 / 367.23 / 372.56) | **271.69** (244.83 / 287.19 / 287.67) | **-42.57 ms** | **-13.55%** |
| **Rune starter `app/`** (unlocked, load ~30, `n=9`) | `first_positive_present` | 504.87 (417.28 / 571.00 / 571.24) | **457.63** (421.16 / 470.63 / 473.82) | **-47.24 ms** | **-9.36%** |
| **Rune minimal** (unlocked, load ~37, `n=9`) | `first_commit` | 184.80 (166.08 / 213.94 / 218.61) | 187.81 (167.34 / 212.33 / 221.90) | +3.01 ms | +1.63% (noise) |
| **Rune minimal** (unlocked, load ~37, `n=8/9`) | `first_positive_present` | 358.01 (314.99 / 389.17 / 393.06) | **331.52** (297.83 / 381.52 / 383.64) | **-26.49 ms** | **-7.40%** |

## Verdict vs. `<100 ms` Target & Remaining Toolkit Floor

Moonframe's own Rust startup on a minimal app is now **~7.4 ms** on GPUI (`workspace_load` 1.7 ms + `Hub::install` 3.1 ms + `MoonframeApp::new` 2.4 ms + `first_view` 0.13 ms) and **~7.1 ms** on Rune (`Ui::open` + `workspace_load` + async icon handoff). On the full 248-component starter `app/`, our optimizations cut **~43–60 ms** (`-13.6%` to `-17.9%` to first GPU commit).

**Neither renderer yet achieves `<100 ms` end-to-end cold start** because the remaining wall time is dominated by upstream toolkit/OS initialization outside Track 7's file ownership:

1. **Rune minimal (~127 ms floor):** `dyld` (10.7 ms for 97 MB binary) + `rune::App::run()` (`+116.8 ms` calm before the first `poll()`/`view()`, covering `winit` NSApplication setup, window creation, and Metal device/metallib pipeline setup).
2. **GPUI minimal (~227 ms floor):** `dyld` (11.8 ms) + `gpui_kit::application().run()` (`+62.6 ms`) + `gpui_kit::init` (`+14.9 ms`) + `opening::window` NSWindow/Metal layer (`+60.3 ms`) + first-frame GPUI text/shader pipeline compilation before `nextDrawable` (`+88.9 ms`).
3. **Starter `app/` next wins (outside Track 7 ownership):**
   - Parallelizing `Library::read` (currently serial across 248 files in `crates/moonframe-core/src/component.rs`, **14.9–16.0 ms**, deferred until open PR #450 lands).
   - Upstream Metal binary pipeline archives (`MTLBinaryArchive`) and lazy shader/theme initialization in `rune` and `gpui` / `gpui-kit` to attack the 117–227 ms toolkit floor.

## 120 Hz Steady-State, Idle Redraws & Two-Window Stall Verification

### 1. `tabbench --foreground` & `idlebench --foreground` (Optimized GPUI Profiler)

Run on physical 120 Hz display (`8.33 ms` refresh reported directly by GPUI, `--backend tmux`, 10 live terminal tabs, load average `89.5 → 100.1`):

| Phase | Switches | Frames | FPS | Over 8.33 ms | Work p50 / p95 / p99 / max (ms) | Shown p50 / p95 / p99 / max (ms) | CPU |
| --- | ---: | ---: | ---: | ---: | --- | --- | ---: |
| `open` | — | 74 | 12.2 | **0 (0.0%)** | 0.49 / 1.05 / 7.01 / 7.01 | 6.80 / 10.33 / 12.87 / 12.87 | 7.1% |
| `idle` | — | 17 | 4.1 | **0 (0.0%)** | 0.56 / 1.32 / 1.32 / 1.32 | 4.69 / 9.95 / 15.53 / 15.53 | 1.5% |
| `flood` | — | 2 | 0.5 | **0 (0.0%)** | 0.46 / 0.93 / 0.93 / 0.93 | 7.78 / 8.69 / 8.69 / 8.69 | 0.5% |
| `colors` | — | 3 | 0.7 | **0 (0.0%)** | 0.43 / 0.68 / 0.68 / 0.68 | 8.08 / 13.43 / 13.43 / 13.43 | 0.7% |
| `switch-250ms` | 32 | 65 | 7.8 | **0 (0.0%)** | 0.51 / 0.76 / 0.86 / 0.86 | 8.06 / 9.00 / 9.75 / 9.75 | 2.1% |
| `switch-33ms` | 243 | 488 | 60.1 | **0 (0.0%)** | **0.53 / 0.73 / 1.04 / 3.42** | **7.95 / 8.25 / 8.59 / 8.85** | 10.7% |

- **Total `tabbench` frames over 8.33 ms:** **0 / 649 (`0.0%`)** — zero 120 Hz regression.
- **`idlebench --foreground` (`app` starter, 6.3 s after 4 s settle):** `5` provider-driven frames (`0.8 fps`), **0 frames over 8.33 ms**, `work` p50/p99 `3.19 / 4.82 ms`, `0` slow frames, `1.8%` CPU.

### 2. Minimal-Window Idle Redraws (`0` Idle Frames Goal)

| Binary | Settle / Measured | Idle Acquires | Idle Presents | Verdict |
| --- | --- | ---: | ---: | --- |
| **Optimized GPUI** (minimal `--no-user`) | 3.0 s / 6.0 s | **0** | **0** | Strictly 0 idle frames |
| **Optimized Rune** (minimal `--no-user`) | 3.0 s / 6.0 s | **0** | **0** | Strictly 0 idle frames |

### 3. Two-Window Stall Independence ([two_window_stall.py](../scripts/explorer/physical-bench/two_window_stall.py))

Single process with two live OS windows (`distinct_metal_layers = 2`) on unlocked 120 Hz display while Window B's `stalled` producer blocked silently for **1.60 s**:

| Binary | Measured Stall | Win A Metal Presents (during stall) | Win A Inter-Present min / p50 / p95 / max | Win A Commit→Present p50 / p99 | Win A Views (during stall) | Win B Views (during stall) | Win B Resumed | Verdict |
| --- | ---: | ---: | --- | --- | ---: | ---: | --- | --- |
| **Optimized GPUI** | 1601.55 ms | **173** | **8.330 / 8.330 / 8.331** / 58.313 ms | 23.90 / 25.16 ms | **112** (max gap 15.12 ms) | **0** | Yes (`seq=2`) | **Pass (`independent: true`)** |
| **Optimized Rune** | 1602.22 ms | **166** | **8.330 / 8.330 / 16.661** / 24.991 ms | 11.34 / 23.03 ms | **112** (max gap 26.52 ms) | **0** | Yes (`seq=2`) | **Pass (`independent: true`)** |

*(Diagnostic observation: even though Window B ran `0` Luau views during its producer stall, Window B's Metal layer still received 53 presents on GPUI and 110 presents on Rune because `fast` updates dirtied the shared workspace notification path; per-window dirty isolation is a clean future efficiency win.)*

## Verification & Reproducibility

```sh
# 1. Core, Rune, and GPUI unit tests & lints
CARGO_TARGET_DIR=/tmp/mf-v2-track7-gpui CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 \
  cargo test --locked -p moonframe-core --lib -- workspace::load perf::startup
CARGO_TARGET_DIR=/tmp/mf-v2-track7-gpui CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 \
  cargo clippy --locked -p moonframe-core --all-targets -- -D warnings
CARGO_TARGET_DIR=/tmp/mf-v2-track7 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 \
  cargo test --locked -p moonframe-rune --lib -- theme::tests icons::tests
CARGO_TARGET_DIR=/tmp/mf-v2-track7 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 \
  cargo clippy --locked -p moonframe-rune --all-targets -- -D warnings
just check-file-size && just check-sorted

# 2. Interleaved back-to-back cold-start comparison & waterfall profile (n=9)
python3 -B scripts/explorer/physical-bench/startup_profile.py \
  --gpui /tmp/mf-v2-track7/opt/moonframe-gpui \
  --baseline-gpui /tmp/mf-v2-track7/baseline/moonframe-gpui \
  --trials 9 --app starter
python3 -B scripts/explorer/physical-bench/startup_profile.py \
  --rune /tmp/mf-v2-track7/opt/moonframe-rune \
  --baseline-rune /tmp/mf-v2-track7/baseline/moonframe-rune \
  --trials 9 --app starter

# 3. 120 Hz steady-state, idle & two-window stall independence
python3 -B scripts/tabbench.py --binary /tmp/mf-v2-track7/opt/moonframe-gpui-profiler --backend tmux --foreground --seconds 8 --idle-seconds 4
python3 -B scripts/idlebench.py --binary /tmp/mf-v2-track7/opt/moonframe-gpui-profiler --foreground --settle 4 --seconds 6 app
python3 -B scripts/explorer/physical-bench/two_window_stall.py \
  --gpui /tmp/mf-v2-track7/opt/moonframe-gpui \
  --rune /tmp/mf-v2-track7/opt/moonframe-rune \
  --stall-seconds 1.6
```
