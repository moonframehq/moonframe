# Provider delivery and input fairness

Both hosts cap a turn at 64 notifications and check a soft 1 ms budget
between deliveries. One expensive event can overrun it. Rune keeps a
leading pair of ready latest-only notifications together even across the
time limit so two inboxes can still paint their initial snapshots together.
It never waits for a pair. The count also bounds a stream of stale events.

- GPUI's `Hub::install` starts `hub/scheduler.rs`. A ready stream used to
  keep the foreground task running. Each event still runs `Hub::route`
  and all window deliveries together. At the limit the task polls the stream
  once more. Pending registers the task, EOF ends it, and a queued event
  waits for a one-shot 1 ms background timer before the next slice.
- Rune's main-window `polled` calls `Ui::take_events` in `poll.rs`.
  The old `try_iter().collect()` could grow as long as producers kept up.
  Now only one event carries over. Its presence requests the next frame
  with `tx.wake_after(Duration::ZERO)`, even if every delivery was stale.
  A send after an empty read has the existing producer wake. The rest of
  the poll, including outgoing messages and app requests, runs each turn.

Both keep FIFO order and defer opening a latest mailbox until delivery.
There is no additional coalescing. Input and effects may interleave with
the rest of a burst. Queue memory and end-to-end latency remain
unbounded. A producer faster than the consumer can
build a backlog. The terminal and view channels in `app/listeners.rs`
carry separate traffic and are unchanged.

## Headless checks

From the repository root on macOS, with dependencies already cached, run

```sh
export CARGO_BUILD_JOBS=3 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo test --offline --locked -p moonframe --no-default-features --lib app::hub::
cargo test --offline --locked -p moonframe-rune --lib -- poll:: tests::wake:: tests::window_restart:: tests::windows::a_provider_reply tests::inbox:: tests::explorer::a_stale_wake tests::explorer::a_click_reaches --test-threads=1
cargo test --offline --locked -p moonframe-rune --lib poll::tests::replay -- --ignored --nocapture
```

The replay alternates the former collect-and-apply loop and the new drain
against 2,048 queued synthetic publications. Each uses a fresh Rune UI
with the same Luau view reading the feed and checks the final value.
Timings cover channel reads and workspace delivery only. They exclude
setup, frame pacing, layout, paint and time between turns.

## Results

Apple M1 Ultra, unoptimized test profile, two alternating pairs in one
process. All times are milliseconds.

| Drain | Turns | First return | p95 | Max | Sum |
|---|---:|---:|---:|---:|---:|
| Former | 1 | 155.21 | 155.21 | 155.21 | 155.21 |
| Bounded | 149 | 1.04 | 1.07 | 1.23 | 155.48 |
| Former | 1 | 155.07 | 155.07 | 155.07 | 155.07 |
| Bounded | 149 | 1.06 | 1.07 | 1.24 | 154.80 |

The gain is earlier opportunities for input. Total delivery work stayed
similar. Wall times vary with load. An earlier run during concurrent builds
saw a 177 ms maximum bounded turn. This is no hard frame-time guarantee.

Four GPUI hub tests and 24 focused Rune tests passed. The replay passed
separately. The unrelated ignored scale study was skipped. Rune exercised
a headless pointer click with pending publications, FIFO Luau effects and
commands, cancelled and replaced revisions, restart and idle wakes. GPUI
used a manually polled task with a simulated timer, including a producer
that refills on delivery and a dropped hub. Native timer pacing, visible
frame times and hardware input latency remain unmeasured.
