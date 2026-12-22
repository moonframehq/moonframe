# Retaining work from a checked slot

After settling, obtain the active owner with `Workspace::slot(owner)`.
Read `Slot::content_revision()` for checked content and layout inputs,
`interaction_revision()` for bindings and `appearance_revision()` for presentation.
Each returns an opaque process-local `Option<u64>`. Compare like channels for
equality. A complete projection needs all three. **Any None bypasses reuse.**
Revalidate the active mount and interaction token before dispatch and resolve
the current action. Tokens confer no permissions.

- Clean hits keep all three. A change in `app.appearance` repaints even when
  Luau skipped the view. A view that reads it can also change layout or actions.
- Each successful evaluation refreshes bindings. Only a plain enabled root
  send button with identical label (at most 128 bytes), source line, default
  presentation and empty slot rules can keep visual work across an update,
  app key change or props change. The check ignores the message payload.
- Reload, style generation change, replacement, changed rows (even cached
  scroll-back) and unclassified evaluations invalidate all three. An unchanged
  clamped window keeps them. Errors, broken children, dirty or missing draws
  and direct live edit/undo swaps bypass until a valid draw is available.

`workspace/slot.rs` stamps `Drawn` at full draw and scoped row refresh and
checks appearance on hits. `workspace.rs` tracks the appearance key in the
existing version pass. `workspace/slot/revisions.rs` issues one relaxed atomic
ID per invalidation, with no tree walk, payload comparison or allocation on
token reads. These cover only the slot's last checked tree. Sleeping owners
keep their last draw. Key children, mount paths, inherited styles, constraints,
zoom, host theme, focus and other renderer state separately. No renderer
automatically uses these tokens yet.

## Reproduce from the repository root

```sh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/core CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
sheprd=/Applications/Sheprd.app/Contents/MacOS/sheprd
"$sheprd" chat rail run --name retained-regressions -- \
  cargo test --locked -p moonframe-core --lib workspace::slot:: -- \
  tests::list_scoped:: workspace::capture::edit::tests:: \
  workspace::load::module_reload::tests:: --test-threads=2
"$sheprd" chat rail run --name retained-timing -- \
  cargo test --locked -p moonframe-core --lib workspace::slot::replay::retained_replay -- \
  --ignored --exact --nocapture
```

39 regressions passed. The timed test in `workspace/slot/replay.rs` runs seven
alternating pairs in one unoptimized test binary. Each arm renders a synthetic
50,000-row list with 128 visible buttons 3,000 times, changes only message
targets at frame 1,000 and scrolls one row at frame 2,000. It checks the first
binding each frame and dispatches the final click to Luau.

| Consumer | Projection builds | First run median µs/frame | Repeat median µs/frame |
| --- | ---: | ---: | ---: |
| Rebuild owned labels and actions | 3,000 | 32.658 | 56.848 |
| Retain by all three tokens | 3 | 22.669 | 21.787 |

Concurrent builds made wall time noisy. The stable result was 2,997 avoided
rebuilds. Both arms include core rendering and revision maintenance. This
comparison does not isolate the overhead of adding tokens or measure native
layout, painting, release performance or end-to-end latency.
