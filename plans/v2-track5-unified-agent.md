# V2 Track 5 — Unified Live-App `--agent` Attachment & Live Relay Trial

## Overview

Track 5 collapses fragmented per-example attachment paths (`live_explorer`, `live_studio`, `window_agent`, ad-hoc scripts) into one opt-in CLI attachment surface on both **GPUI** (`moonframe::Moonframe`) and **Rune** (`moonframe_rune::Moonframe`), and proves the unfamiliar-agent inspection, review, reload, and selective-undo workflow on a **live populated Relay window** (plus Starter) with zero private conversation-ID leaks.

## Unified CLI & Attachment Architecture

Both renderers share the exact same four-module implementation under `crates/moonframe/src/launch/agent/` (linked from `crates/moonframe-rune/src/launch/agent.rs` via `#[path]`, zero duplication):

| Module | Lines | Responsibility |
| --- | ---: | --- |
| `crates/moonframe/src/launch/agent/cli.rs` | 818 | `--agent` / `--agent-stdio` / `--agent-socket <path>` parsing, sealed refusal, `0o600` symlink-safe Unix socket binding + drop cleanup, `Moonframe::causal_window_agent`, pick recording, trusted host review socket (`MOONFRAME_AGENT_REVIEW_SOCKET`), unit tests |
| `crates/moonframe/src/launch/agent/discover.rs` | 695 | Generic mounted-owner discovery, bounded static `CaptureGrant` interning, automatic selection between `PrivateLayout` (`scope: "picked_layout"`, `action_permission: "none"`) for private messaging/list components and `PublicAction` (`scope: "picked_owner"`, `action_permission: "read"`), Luau `ui.width_decision` parsing, strict allowlisted v2 causal redaction |
| `crates/moonframe/src/launch/agent/review.rs` | 529 | Proposal preparation, off-UI-thread inert replay (`LayoutJob::run_inert` / `ThresholdReviewJob::run`), `ReviewController<LayoutReviewAdapter>` & `ReviewController<ThresholdReviewAdapter>`, `confirm.luau` shell verification via `ReviewSummary::review_shell_luau()`, trusted review decisions (`summary`, `reject`, `approve`, conflict/stale guards, `commit_reviewed`) |
| `crates/moonframe/src/launch/agent/session.rs` | 579 | Background NDJSON protocol thread (`serve_ndjson`), duplicate-key-safe JSON wire parser (`MAX_LINE = 4096`, `MAX_ACTION_LINE = 32 KiB`), `describe`, `status`, `picked`, `actions`, `query`, `explain`, `propose_site`, `propose_site_undo`, `outcome`, `publish_explanation` |

### Entry Points & Hooks

- **GPUI**: `crates/moonframe/src/cli.rs` (713 lines), `crates/moonframe/src/launch.rs` (543 lines), `crates/moonframe/src/app/picking.rs` (421 lines).
- **Rune**: `crates/moonframe-rune/src/launch.rs` (596 lines), `crates/moonframe-rune/src/launch/agent.rs` (18 lines).
- **Trial harness**: `scripts/explorer/agent-trial/{protocol.py,agent.py,relay_driver.py,run_trial.py,test_trial.py}` (500–631 lines each).

### Safety, Privacy & Performance Invariants

1. **Opt-in only & refused in sealed builds**: Disabled by default. When `--agent` is omitted, zero background threads, zero sockets, and zero idle redraws are created (the picking hook checks a single `AtomicBool::load(Ordering::Relaxed)`). In `--features sealed` builds, `--agent`, `--agent-stdio`, and `--agent-socket` are rejected at CLI parse time before any window opens.
2. **Subcommand isolation**: Option parsing stops at the first non-option token, preserving commands such as `moonframe pane new --agent NAME`, and refuses `--agent` on non-window subcommands (`--check`, `app`, etc.).
3. **Private Unix socket hardening**: `--agent-socket <path>` creates the listener with mode `0o600`, refuses symlinks or non-socket paths, checks whether an existing socket has a live listener before unlinking stale files, and unlinks the socket on clean drop.
4. **Zero UI-thread blocking**: Protocol I/O (`stdin`/`stdout` or Unix socket) and candidate inert replay (`LayoutJob::run_inert` / `ThresholdReviewJob::run`) execute on background threads; workspace reads run as short non-blocking closures via the existing capture hook.
5. **Zero private wire leaks on Relay**: When an app exposes a private `ui.width_decision` component (Relay's `conversation-list.luau`), discovery selects `scope: "picked_layout"` and `action_permission: "none"`, redacts causal explanations through an allowlist, and keeps `MOONFRAME_AGENT_REVIEW_SOCKET` strictly off the public `--agent` wire. Wire assertions verify zero conversation IDs (`thread:alice`, `thread:maya`, `thread:group-ops`), contact names, message excerpts, file paths, or constant names (`INLINE_TIME_MIN`) appear in any wire reply or review summary.

---

## Verification Results

All Cargo commands ran isolated in `CARGO_TARGET_DIR=/tmp/mf-v2-track5`.

### 1. Rust Unit, Integration, Sealed & Lint Checks

| Check | Result | Timing |
| --- | --- | ---: |
| `cargo test --locked -p moonframe-rune --lib launch::` | **6 passed, 0 failed** (CLI flags & subcommand safety, `0o600` symlink-safe Unix socket, Relay wide control + full review/reject/conflict/stale/approve/reload/undo lifecycle preserving unsent draft) | 0.12s |
| `cargo test --locked -p moonframe-rune --test unified_agent` | **1 passed, 0 failed** (`Moonframe::causal_window_agent` v2 causal explanation with zero leaks) | 0.01s |
| `cargo test --locked -p moonframe --lib launch::` | **10 passed, 0 failed** (including all 3 `launch::agent::cli::tests`) | 0.18s |
| `cargo test --locked -p moonframe --test unified_agent` | **1 passed, 0 failed** (`Moonframe::causal_window_agent` v2 causal explanation with zero leaks) | 0.01s |
| `cargo test --locked -p moonframe-rune --features sealed --lib launch::agent::cli::tests::cli_parses_agent_flags_and_preserves_pane_subcommand` | **1 passed, 0 failed** (confirms `--agent`, `--agent-stdio`, `--agent-socket` refused in sealed builds) | 0.00s |
| `cargo clippy --locked -p moonframe-rune --lib --test unified_agent -- -D warnings` | **0 warnings** | 7.52s |
| `cargo clippy --locked -p moonframe --lib --test unified_agent -- -D warnings` | **0 warnings** | 6.94s |
| `python3 scripts/explorer/agent-trial/test_trial.py -v` | **9 passed, 0 failed** (incl. `picked_layout` privacy controls & Unix socket transport roundtrip) | 0.03s |
| `just check-file-size && just check-sorted` | **PASSED** (all source files <= 1,000 lines; all `keep-sorted` regions sorted) | <1s |

### 2. Live Populated Relay Trials (GPUI & Rune, `stdio` & `socket`, `heuristic` & `--llm-cmd`)

Each suite stages a disposable populated Relay copy inside the platform temp directory (`std::env::temp_dir()`, never touching repo files), boots a real `moonframe` binary (`moonframe-app` default GPUI build or `--no-default-features --features rune` build) with `--agent` or `--agent-socket`, and executes:

1. `explain-only-narrow` (260 pt sidebar, explain-only goal) -> v2 causal explanation, **0 proposals**, 0 private leaks.
2. `wide-control-320` (320 pt sidebar, change goal) -> `offer_present: false`, **0 proposals**, 0 private leaks.
3. `full-journey-reject-conflict-approve-undo` (260 pt sidebar) -> proposal -> `confirm.luau` shell verified (`rendered: true`, `"Minimum width for inline time changes from 0 to 280 pt."`) -> reject (0 writes) -> conflict guard (`error: "conflict"`, wire receipt `state: "conflict"`, 0 writes) -> approve (`commit_reviewed`) -> live file-watcher reload (`state: "loaded"`, `minimum: 280`, `kind: "hidden"`) -> selective undo -> approve -> live reload (`minimum: 0`, `kind: "visible"`, exact original bytes restored).

| Renderer | Transport | Backend | Passed | Timings (explain / wide / full journey) |
| --- | --- | --- | :---: | --- |
| **Rune** | `--agent` (`stdio`) | `heuristic` | **3 / 3** | 697 ms / 629 ms / 911 ms |
| **Rune** | `--agent-socket` | `heuristic` | **3 / 3** | ~700 ms / ~650 ms / 1,155 ms |
| **Rune** | `--agent-socket` | `--backend llm --llm-cmd` | **3 / 3** | 872 ms / 820 ms / 1,506 ms |
| **GPUI** | `--agent` (`stdio`) | `heuristic` | **3 / 3** | 1,293 ms / 877 ms / 1,411 ms |
| **GPUI** | `--agent-socket` | `heuristic` | **3 / 3** | ~1,300 ms / ~880 ms / 1,565 ms |
| **GPUI** | `--agent-socket` | `--backend llm --llm-cmd` | **3 / 3** | 1,008 ms / 858 ms / 1,694 ms |

**Total live populated Relay cases passed: 18 / 18 (0 private leaks, 0 repo writes).**

### 3. Live Starter `--agent` Verification (GPUI & Rune)

Launching `moonframe --no-user --agent` directly against the default Starter app on both renderers returns identical v2 causal inspection responses:

```text
starter/rune: version=1 scope=picked_owner owner=looks action=looks.tabs id=stylesheet explain_v=2 winners=7
starter/gpui: version=1 scope=picked_owner owner=looks action=looks.tabs id=stylesheet explain_v=2 winners=7
```

---

## One-Command Run Instructions

### Build Binaries

```sh
# Rune renderer binary
cargo build --locked -p moonframe-app --no-default-features --features rune --bin moonframe

# GPUI renderer binary
cargo build --locked -p moonframe-app --bin moonframe
```

### 1. Automated Live Relay Trials (`heuristic` and `--llm-cmd`)

```sh
# Rune + Relay over --agent (stdio)
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --app relay --renderer rune --transport stdio \
  --binary target/debug/moonframe

# Rune + Relay over --agent-socket
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --app relay --renderer rune --transport socket \
  --binary target/debug/moonframe

# GPUI + Relay over --agent-socket with external --llm-cmd hook
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --app relay --renderer gpui --transport socket \
  --backend llm --llm-cmd "python3 scripts/explorer/agent-trial/llm_cmd_example.py" \
  --binary target/debug/moonframe
```

### 2. Automated Explorer Trials (`heuristic` and `--llm-cmd`)

```sh
# Explorer suite (heuristic)
python3 scripts/explorer/agent-trial/run_trial.py --mode suite --app explorer

# Explorer suite (--llm-cmd)
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --app explorer \
  --backend llm --llm-cmd "python3 scripts/explorer/agent-trial/llm_cmd_example.py"
```

### 3. Live Real-LLM + Human-in-the-Loop Sessions (`OPENAI_API_KEY` / `ANTHROPIC_API_KEY` / `GEMINI_API_KEY`)

Export one provider key (optional `--model <name>` overrides the default model):

```sh
export OPENAI_API_KEY=...       # or ANTHROPIC_API_KEY=... or GEMINI_API_KEY=...
```

**Option A — Attach a real LLM to a running Starter or Relay window over `--agent-socket`:**

```sh
# Terminal 1: launch Starter (or Relay via --profile relay) with an opt-in private Unix socket
target/debug/moonframe --agent-socket /tmp/moonframe-agent.sock
# (For Relay: link examples/relay once with `moonframe app link examples/relay --yes`,
#  then run `target/debug/moonframe --profile relay --agent-socket /tmp/moonframe-agent.sock`.)

# Terminal 2: attach the unfamiliar LLM agent in live interactive mode
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode live --app relay --socket /tmp/moonframe-agent.sock --backend llm
```

**Option B — Launch Relay or Starter directly over `--agent` (stdio) with a real LLM:**

```sh
# Relay automated suite driven by a real LLM
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode suite --app relay --renderer gpui --transport socket \
  --backend llm --binary target/debug/moonframe

# Interactive human-in-the-loop Explorer session driven by a real LLM
python3 scripts/explorer/agent-trial/run_trial.py \
  --mode live --app explorer --backend llm
```

In live interactive mode (`--mode live`), the human interacts directly with the visible window (clicking/picking elements, resizing panes, typing questions, approving or rejecting proposals in the review dialog) while the external agent communicates strictly over the opt-in `--agent` / `--agent-socket` channel.
