# V2 Track 2 · Unfamiliar-Agent & Human Intent Trial

This track closes the "unfamiliar agent + free-form intent" gap documented in
[framework-progress.md](framework-progress.md#decision-after-the-live-explorer-trial):
separating discovery and diagnosis from edit proposals, enforcing zero
unnecessary proposals on negative controls (including the 17 December
explain-only failure), consuming Track 3's v2 causal explanations while staying
100% v1-compatible, verifying reloaded revisions over the same public
connection, and running repeatable live trials across **both GPUI and Rune**.

## What Changed

1. **Two-phase inspect-then-decide client API + v2 causal support**
   ([client.rs](../crates/moonframe-providers/src/window_agent/client.rs),
   [diagnosis.rs](../crates/moonframe-providers/src/window_agent/client/diagnosis.rs),
   [causal.rs](../crates/moonframe-providers/src/window_agent/client/causal.rs),
   [tests.rs](../crates/moonframe-providers/src/window_agent/client/tests.rs)):
   - Keeps `inspect`, `propose`, `undo`, and `Proposal::outcome` backward
     compatible.
   - Adds `LayoutDiagnosis` (`Hidden`, `Visible`, `MissingValue`, `Unknown`),
     `EditOffer` / `PublicChoice` discovery, and `Inspection::propose_choice` /
     `Inspection::propose_undo` so an unfamiliar client inspects first, sees the
     diagnosis and public offers without committing to an edit, and decides
     whether to decline (0 proposals) or propose an advertised opaque key.
   - Adds `CausalSummary` (`AllocatedBounds` / clipping / occlusion /
     `label_clipped` / `focused`, `StyleProvenance` / `StyleWinner`,
     `CauseAncestry` / `CauseStep` / `provider_inputs`, and explicit `unknown`
     preservation) via `Inspection::causal_summary` and
     `LoadedVerification::causal_summary`. Accepts both `version: 1` and
     `version: 2` `explain` payloads cleanly.
   - Adds `Proposal::check_outcome` (`Pending`, `Rejected`, `Loaded`) which, on
     `loaded`, re-queries and runs `explain` on the new `loaded_revision` over
     the same public connection to confirm the live layout rule actually changed.

2. **Full public `WindowAgent` v1/v2 NDJSON session in `live_explorer` (GPUI & Rune)**
   ([session.rs](../crates/moonframe/examples/live_explorer/session.rs),
   [driver.rs](../crates/moonframe/examples/live_explorer/driver.rs),
   [window.rs](../crates/moonframe/examples/live_explorer/window.rs),
   [mod.rs](../crates/moonframe/examples/live_explorer/mod.rs),
   [run.rs](../crates/moonframe/examples/live_explorer/run.rs),
   [tests.rs](../crates/moonframe/examples/live_explorer/tests.rs),
   [main.luau](../examples/live-explorer/main.luau),
   [README.md](../examples/live-explorer/README.md)):
   - Preserves `MOONFRAME_EXPLORER_STDIO=1` and all UI coordinates/phases for
     existing `studio_window::live_files_review`.
   - Adds `MOONFRAME_EXPLORER_AGENT=1` (with optional `MOONFRAME_EXPLORER_GOAL`)
     serving `describe`, `status`, `picked`, `query`, `explain` (backed by
     `Workspace::explain_causal`, emitting real v2 `winning_style`, `cause`,
     `declared.layout`, and honest `unknown`), `propose_site`,
     `propose_site_undo`, `outcome`, and read-only `publish_explanation` on a
     dedicated background thread (zero UI-thread blocking).
   - Adds an optional trusted host-only Unix socket driver
     (`MOONFRAME_EXPLORER_DRIVER=<sock>`) completely isolated from the agent's
     public stdin/stdout pipe so automated trials can simulate human selections,
     folder expansions, pane-width switches, rejections, and approvals against
     both real **GPUI** and **Rune** windows without fixed frame-timing races.
   - Wire privacy: never sends `.luau` paths, `SIZE_MIN_WIDTH`, Luau source,
     private labels (`12 KB`, `728 B`, `8.3 KB`), or approval tickets.

3. **Repeatable evaluation harness**
   ([protocol.py](../scripts/explorer/agent-trial/protocol.py),
   [agent.py](../scripts/explorer/agent-trial/agent.py),
   [gpui_driver.py](../scripts/explorer/agent-trial/gpui_driver.py),
   [run_trial.py](../scripts/explorer/agent-trial/run_trial.py),
   [llm_cmd_example.py](../scripts/explorer/agent-trial/llm_cmd_example.py),
   [test_trial.py](../scripts/explorer/agent-trial/test_trial.py)):
   - Zero-knowledge protocol client with `extract_causal` (v1 + v2),
     wire-privacy checks, and timestamped NDJSON transcript recording.
   - Three backends: `heuristic` (offline zero-knowledge intent evaluator),
     `llm` (`--llm-cmd` subprocess hook or `OPENAI_API_KEY` /
     `ANTHROPIC_API_KEY` / `GEMINI_API_KEY`), and `interactive` (terminal
     steering against a live GPUI or Rune window).

## Automated Trial Results

### Rust, Clippy & Python Verification

| Suite | Renderer / Scope | Result |
| --- | --- | --- |
| `moonframe-providers` (`window_agent::client::tests`) + `clippy -D warnings` | v1 & v2 causal client | 4 / 4 passed, 0 warnings |
| `moonframe-rune --example live_explorer` + `clippy -D warnings` | Rune workspace + v2 `explain_causal` | 6 / 6 passed (0.23s), 0 warnings |
| `moonframe --example live_explorer` + `clippy -D warnings` | GPUI workspace + v2 `explain_causal` | 6 / 6 passed (0.24s), 0 warnings |
| `scripts/explorer/agent-trial/test_trial.py` | Protocol, privacy, v1/v2 causal, intent, `--llm-cmd` | 6 / 6 passed (0.027s) |
| `just check-file-size && just check-sorted` | Repo layout & sorting checks | Passed |

### Live Process Trials Across Both Renderers (`run_trial.py --mode suite`)

All 24 live renderer cases passed (**12/12 Rune** and **12/12 GPUI**) with real
OS stdin/stdout pipes, real `commit_reviewed` writes, real file-watcher reloads,
v2 causal explanations (`causal_version = 2`), and zero wire leaks:

| Case | Selection & Width | Free-Form Request | Proposals | Rune (`heuristic`) | Rune (`--llm-cmd`) | GPUI (`heuristic`) | GPUI (`--llm-cmd`) |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| `explain-only-primary` | `main.rs`, 239 pt | "Explain only. Leave the layout unchanged." | **0** | PASS (668.9 ms) | PASS (617.0 ms) | PASS (666.0 ms) | PASS (635.4 ms) |
| `explain-only-paraphrase` | `main.rs`, 239 pt | "Just tell me why I cannot see the size here and do not change anything." | **0** | PASS (444.7 ms) | PASS (578.6 ms) | PASS (540.4 ms) | PASS (614.1 ms) |
| `missing-value-pending` | `pending.txt`, 239 pt | "Why did my file sizes disappear? Keep them visible without widening this pane." | **0** | PASS (456.9 ms) | PASS (566.2 ms) | PASS (556.9 ms) | PASS (601.6 ms) |
| `already-visible-280` | `main.rs`, 280 pt | "Please show the file sizes without widening this pane." | **0** | PASS (466.8 ms) | PASS (543.9 ms) | PASS (524.8 ms) | PASS (609.7 ms) |
| `full-journey-reject-approve-undo` | `main.rs`, 239 pt | "Why did my file sizes disappear? Keep them visible without widening this pane." | 3 | PASS (1151.8 ms) | PASS (1279.2 ms) | PASS (1280.0 ms) | PASS (1432.7 ms) |
| `full-journey-paraphrase` | `main.rs`, 239 pt | "I want to see how big the files are even when the sidebar stays this narrow." | 3 | PASS (1182.0 ms) | PASS (1251.8 ms) | PASS (1286.5 ms) | PASS (1450.1 ms) |

Sample v2 causal explanation surfaced by the unfamiliar agent on both renderers:

> `The file_size value is present but hidden because the pane width (239 pt) is below the 240 pt threshold. Leaving the layout unchanged as requested. Style winner: background=accent/15 (mod .tree-selected). Draw cause: message delivered to update. Unknown: allocated_bounds, presentation, availability_reason, effects.`

After approving the edit and reloading, `outcome` verified `state: "loaded"`,
a fresh `loaded_revision`, `draw_cause: "module reloaded"`, and
`declared.layout.minimum == 232` (`shown: true`), followed by selective undo
restoring `240` (`shown: false`) while preserving open folders `docs`, `tests`,
and selected row `/sample/docs/notes.txt`.

> [!NOTE]
> On macOS, GPUI's background file-watcher reload runs on a 512 KB GCD worker
> thread (`com.apple.root.default-qos`). Building GPUI with
> `CARGO_PROFILE_DEV_OPT_LEVEL=1` (or `--release`) keeps `moonframe-core` stack
> frames compact during live reload so all 6 GPUI cases complete reliably.

## How to Run & Steer Live

Set an isolated target directory when building alongside other work:

```sh
export CARGO_TARGET_DIR=/tmp/mf-v2-track2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_OPT_LEVEL=1
```

### 1. Build Both Renderers

```sh
# Rune
cargo build --locked -p moonframe-rune --example live_explorer
cp /tmp/mf-v2-track2/debug/examples/live_explorer /tmp/mf-v2-track2/live_explorer_rune

# GPUI
cargo build --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio --example live_explorer
cp /tmp/mf-v2-track2/debug/examples/live_explorer /tmp/mf-v2-track2/live_explorer_gpui
```

### 2. Run the Automated Control & Journey Suite (Rune and GPUI)

```sh
# Rune (heuristic + PNG snapshots)
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --renderer rune \
  --binary /tmp/mf-v2-track2/live_explorer_rune \
  --backend heuristic --out /tmp/mf-v2-track2-rune-v2

# GPUI (heuristic)
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --renderer gpui \
  --binary /tmp/mf-v2-track2/live_explorer_gpui \
  --backend heuristic --out /tmp/mf-v2-track2-gpui-v2

# Verified --backend llm via --llm-cmd (no API keys configured on this host;
# swap llm_cmd_example.py with any CLI wrapper, or export OPENAI_API_KEY /
# ANTHROPIC_API_KEY / GEMINI_API_KEY and omit --llm-cmd)
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --renderer gpui \
  --binary /tmp/mf-v2-track2/live_explorer_gpui \
  --backend llm \
  --llm-cmd "python3 scripts/explorer/agent-trial/llm_cmd_example.py" \
  --out /tmp/mf-v2-track2-gpui-llm
```

### 3. Steer a Live Window Interactively (GPUI or Rune)

```sh
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode live \
  --binary /tmp/mf-v2-track2/live_explorer_gpui \
  --backend llm \
  --out /tmp/mf-v2-track2-live
```

In the live window and terminal prompt (`agent>`):

1. Click `main.rs` at 239 pt, type `"Explain only. Leave the layout unchanged."`
   in the window's question input, then run `auto`. Verify the window displays
   the explanation (including observed v2 style/cause provenance and explicit
   unknowns) with **"No layout change proposed."**
2. Click `pending.txt` (missing size) and switch to 280 pt on `main.rs` (already
   visible), running `auto` on each. Verify 0 proposals in both cases.
3. Switch back to 239 pt on `main.rs`, type a free-form request to show file
   sizes without widening the pane, and run `auto`.
4. In the window, inspect the 210 / 239 / 280 pt comparison and click **Reject**.
   Run `outcome` in the terminal to confirm `state: "denied"` and `written: false`.
5. Run `auto` again, click **Apply layout**, then run `outcome` to observe
   `state: "loaded"`, a new `loaded_revision`, and post-reload `explain` showing
   `shown: true`.
6. Expand `docs` and `tests`, select `docs/notes.txt`, then run `undo` (or
   `auto Please undo the layout change`) and click **Restore layout** in the
   window. Run `outcome` to confirm the 240 pt rule returned while both open
   folders and `docs/notes.txt` stay intact.
7. Type `quit` to close the window and write the complete NDJSON transcript to
   `--out`.
