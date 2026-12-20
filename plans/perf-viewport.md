# Fixed-height lists in GPUI

`render/list.rs` still owns placement, overscan requests, range/end readers,
the scrollbar and the full content height. After `Leaving::plan` (including
the last departing row), `list/viewport.rs` can reserve the entire typed
buffer against the original frame counter. Rejection spends nothing, so the
ordinary warning still appears at node 50,000. Plain stacks clear prior scroll
targets and end requests in the original traversal.

Only positive integral fixed heights at unit zoom qualify, with at least
16 buffered rows and a total height up to 2²⁴ points. A row may be a
static text, icon, divider, spacer or a flat stack of those leaves with an
optional key and local string click message. The guard checks offscreen
descendants too. Nested containers, pointer handlers, keys for focus,
named states, rich metadata, inspection, animation and uncertain contexts
stay eager. During layout GPUI can request a complete accessibility tree
or inspector picking, in which case all checked rows are built before prepaint.

The canvas owns a bounded copy of the exact typed buffer (2,048 nodes and
128 KiB of variable payload per list). Prepaint intersects its current bounds
with the window content mask and draws intersecting rows through the existing
node renderer and clipped row wrapper. This avoids re-fetching by list ID.
It still pays for preflight, copying and a temporary painter. The typed
window, pre-render sync and refill policy are unchanged. Growth beyond the
buffer can still require a refill. No new timer or redraw request is involved.

## Headless replay

Run from the repository root on macOS. Only the test binary has the eager
switch. The benchmark alternates order in one window with the same synthetic
1,000-row list, 64 buffered rows and a 100-point clip. It times refresh,
draw and arena cleanup, discards five warm-up pairs, then reports nearest-rank
median and p95 for 50 pairs.

```zsh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/gpui
export CARGO_BUILD_JOBS=3 CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
viewport_test() {
    /Applications/Sheprd.app/Contents/MacOS/sheprd chat rail run --name "$1" -- \
        cargo test --locked -p moonframe --no-default-features \
        --features markdown,alacritty,docs,messaging --lib "$2" -- \
        --test-threads=1 "${@:3}"
}
viewport_test List e2e::list_
viewport_test Budget render::list::
viewport_test ListEnds e2e::reach_end:: e2e::scroll_end:: e2e::view_access::reads_list
viewport_test Frames e2e::list_viewport::paired_frames --ignored --nocapture
```

## Observations

On the shared Apple Silicon Mac, unoptimized test profile, same executable
and window, with other builds running, the paired replay measured

| Mode | Typed rows | Native rows | Median | p95 |
| --- | ---: | ---: | ---: | ---: |
| Eager | 64 | 64 | 2.231 ms | 2.431 ms |
| Current clip | 64 | 5 | 0.848 ms | 0.993 ms |

The benchmark and ListEnds filters ran directly through the Sheprd rail
on the binary printed by Cargo because a repeat Cargo invocation stalled.
These numbers cover headless CPU work. They do not measure GPU presentation,
a release build, real provider workloads or native assistive technology.

Passed 26 list end-to-end tests, 33 list renderer tests, 14 end and coverage
checks, plus the benchmark. The first-draw replay grows the pane from 100
to 200 points, shrinks it to 73 and restores 200 without changing the window
(10, 4, 10 native rows). A jump to y = 8,005 shows parts of rows 401 and
411. Clicking the last five points reaches row 411 once. Other probes cover
ancestor clipping, inspection, simulated accessibility activation, offscreen
focus, the final animated exit and shared node exhaustion across 27 mounts.
