# Desktop 19 · Rune input

The [sleeve fixture](../crates/moonframe-rune/src/desktop/tests/desktop_input.rs)
runs a Luau editor in a headless Rune `Runtime<Ui>` with Moonframe's real view,
key hook and poll. It exercises the blocked-provider case in
[the acceptance run](desktop-next.md#acceptance-run).

## Reproduce

Run from the workspace root on Unix with the locked dependencies already cached.

```sh
export CARGO_BUILD_JOBS=3 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0
cargo test --locked --offline -p moonframe-rune --no-default-features --features desktop --lib desktop::tests
cargo test --locked --offline -p moonframe-rune --no-default-features --features desktop --lib desktop_input::preedit_frame_cost -- --ignored --nocapture --test-threads=1
```

The first command includes the existing host routing tests. Filter on
`desktop_input` for just the sleeve. The library's `desktop` feature enables the
provider session. The app's separate `rune` feature also enables Ghostty and
needs Zig. CI's combined `moonframe-app/rune,moonframe-app/desktop` job uses
the same `desktop::tests` filter. The standalone Rune check omits desktop.

## What the tests establish

- Tab reaches the populated title. AccessKit reports the field role, name,
  value and selected “A” in “Side A”. Before the fix the label was absent
  and Rune collapsed the requested byte range 5..6 to 6..6. Rune now uses
  core's clamped range. A nonblank placeholder supplies the name even after
  typing. Fields without one still need a naming API. Neither the value nor
  the internal id serves as a fallback.
- Tab used to stay in the field. With full keyboard access, Tab skips the
  disabled Stop control and reaches Save sleeve. Space activates it once.
  Shift–Tab returns to the title. A pointer press on Save preserves focus,
  marked text and selection. Rune's selection-preserving press option also
  keeps selectable page text selected. Cancelling composition leaves the
  original draft untouched.
- A real `DesktopHost` preview worker signals entry into its read and waits
  on a channel. While it waits, Right then Shift–Left selects “A” backwards.
  Rune accepts marked “う”, the accepted reply, marked “うみ” and Enter.
  Enter does not submit during composition. Releasing the worker delivers
  running and completed. Each reply changes the visible status while the
  field keeps its keyboard and AccessKit focus, original value, selection
  direction and marked range. One commit of “海” yields “Side 海”, one
  change, and a collapsed byte caret at 8. Enter then submits once.

The test calls `Ui::route_desktop` with a generation-bound request and posts
real replies via `Runtime::update_if` and `Ui::desktop_reply`. A test channel
stands in for the native window queue. The source and playback sink use
synthetic bytes. This covers neither audible playback nor a native event loop.
The separate two-inbox test checks sibling focus, scrolling and paint.
Covered-window redraws and wakeups remain unmeasured.

## Headless timing

One paired run on the same Apple Silicon Mac, unoptimized test profile,
Rune `a8ca769`. Each sample queues alternating “u” and “umi” preedits and
runs one headless frame, checking that a commit occurred. Both builds start
with the caret at the end. Discard 50 warmups and measure 500 samples.
To repeat the baseline, keep the fixture and test wiring in both builds
and vary only [the renderer](../crates/moonframe-rune/src/render/leaves.rs).

| Microseconds | p50 | p95 | p99 |
| --- | ---: | ---: | ---: |
| Before | 87.584 | 96.375 | 98.042 |
| After | 94.041 | 98.167 | 105.708 |

These samples include CPU frame construction. One pair cannot separate run
variance from the cost of the changes. Cold launch, native input latency,
GPU presentation and 120 Hz pacing remain open. The Japanese regression
exercised Rune's IME API directly. ICU4X reported a missing Chinese/Japanese
segmentation model locally. No OS candidate panel, word segmentation,
or screen reader speech was verified.

## Native keyboard check

In a macOS VM, the Rune window ran a copy of the sleeve fixture with
initial field focus and a heading. The selected A in Side A was replaced
by B. With macOS Keyboard Navigation enabled, Tab skipped Stop preview
and focused Save sleeve. Space incremented the save count once. With
Keyboard Navigation disabled, Tab left the caret in the editor.

[Selected range](../docs/screenshots/desktop-rune/19-selection.png) ·
[Keyboard save](../docs/screenshots/desktop-rune/19-saved.png)
