# Deterministic Workspace replay

Run from the repository root with Python 3.9+ and the locked Rust toolchain.
The example embeds the repo's conversation-list, avatar and count-bubble
sources, writes a temporary mod and opens a headless Workspace. It accepts
only synthetic event parameters. No profile, live provider or window is needed.

```sh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/core CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo build --locked -p moonframe-core --example perf_replay
python3 -B scripts/perf/replay/test_replay.py -v
w="$CARGO_TARGET_DIR/debug/examples/perf_replay"
p=scripts/perf/replay/replay.py
d=$(mktemp -d)
python3 "$p" record "$d/base.json" --worker "$w" --repeat 10
python3 "$p" replay "$d/base.json" "$d/reuse.json" --worker "$w" --reuse --repeat 10
python3 "$p" compare "$d/base.json" "$d/reuse.json"
python3 "$p" --json compare "$d/base.json" "$d/reuse.json"
```

For a code change, record on the base build, rebuild the worker on the
candidate and omit `--reuse` to inherit the recorded setting. Use the same
profile and hardware. Each repetition starts a fresh process and Workspace.
The versioned JSON contains ordered events, one checked output per event and
raw samples in event order. Replay consumes the saved sequence. Compare
works offline. Put `--json` before any command for a summary on stdout.

The 10,000-row SharedList starts at ListWindow::FIRST. The host requests
16-row windows including one-row shifts, reverse scrolls and a clipped tail.
Updates edit visible and offscreen previews and rotate IDs. Clicks follow
semantic IDs across moves. After every operation the worker verifies row
order, preview, selection, action identity and availability, window bounds,
and mod state including the delivery count. Clicks must send the exact local
selection message. Replay checks ViewTree::lines(), list metadata and state
against the recording, including intermediate steps. A changed sequence,
invariant failure or output mismatch exits nonzero. Timing and work deltas
are advisory. The tests include intentional behavioral failures.

## Measurement

Timers wrap Workspace::set_host, set_list_window, or view_act plus dispatch.
Fixture construction, finding the target reference, assertions and output
are excluded. Median and nearest-rank p95 pool events of each kind across
runs, including the first larger publication. Work is mean ListSource::get
calls and Workspace::views_run increments per event. Reads count source
materializations, including cache misses at the data layer. They do not
measure checked-row construction. Deltas are candidate minus baseline.

Observed on arm64 macOS at 742d1fd7d with this harness, dev profile,
10 repetitions per mode back to back. All 21 steps matched on every run.
This compares the existing component's reuse_rows off and on in one binary.

| Event | Median µs off → on | p95 µs off → on | Reads/event both | Views/event both |
|---|---:|---:|---:|---:|
| Update | 2308 → 578 | 11685 → 12411 | 25.60 | 1 |
| Scroll | 160 → 145 | 2271 → 2620 | 3.55 | 0 |
| Click | 2377 → 733 | 9300 → 1219 | 13.60 | 1 |

Update and scroll p95 rose despite lower medians. Concurrent builds and
unoptimized code limit timing conclusions. This tests synchronous semantic
output only. Pixel layout, paint, queue latency, event pacing and frame
deadlines remain unverified.

## Future host integration

Under an explicit synthetic test mode, feed the same events to
`crates/moonframe/src/app/hub.rs` (Delivery::Share → published_input),
`render/list/sync.rs` (sync → set_list_window) and `app/acting.rs`
(act_on_view → dispatch). Wait for the corresponding presented frame before
advancing and correlate its profiler sample with the event index. Keep the
fixture isolated and serialize results off the UI thread. The current
worker needs no host changes and records no live app events.
