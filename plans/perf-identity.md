# Rune list motion

[Painter::list](../crates/moonframe-rune/src/render/containers.rs) keeps the
existing scroll handle, spacers, row heights, anchor and refill behavior.
[Painter::list_rows](../crates/moonframe-rune/src/render/containers/identity.rs)
zips the whole built buffer with `List::transition_keys()` once per paint.
The native path includes mount, owner, list ID, root kind, key kind and
the escaped key and action fields. Descendants inherit it through `Place`.
Each paint still builds the current nodes and handlers. Named editors use
the existing owner and field ID. For unnamed editors under an explicitly
keyed row, the storage key keeps the row key and child path but excludes
the action suffix. A separate optional path carries this identity through
children and mounts without parsing stack keys. Switching from open to
edit resets paint while the draft and caret follow the key through a
reorder. A semantic-only row still needs the action and ID to distinguish
it from its siblings.

Rows leave without an exit animation since eviction alone cannot tell us
that data was deleted. Continuing rows keep their color springs. A duplicate
or anonymous row has an extra native parent keyed by workspace view count,
buffer origin and slot. That resets even children with explicit springs
while preserving the old host slot for inspector and field lookup. A full
view run elsewhere can also remount such a row. A window-only refresh can
move the origin without running a view. Only built siblings can be checked
for duplicates. Recycling a unique ID for unrelated data with the same
action remains indistinguishable from a continuing row.

## Headless replay

Run from the repository root. The comparison build used `742d1fd7d` with
the motion tests applied before wiring the new painter. The final fixture
also checks for a table message to support Enter. Replay messages are
strings on both builds. Run the ignored
replay separately on each build. The regression tests intentionally fail
on the positional painter.

```sh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/rune CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
rail=/Applications/Sheprd.app/Contents/MacOS/sheprd
"$rail" chat rail run --name RuneChecks -- cargo test --locked -p moonframe-rune --lib -- \
  render::containers::identity:: tests::fields:: tests::focus_keys:: \
  tests::motion:: tests::inbox:: tests::stack_ends:: tests::scroll_sync:: --test-threads=1
"$rail" chat rail run --name RuneReplay -- cargo test --locked -p moonframe-rune --lib \
  tests::motion::identity::replay -- --exact --ignored --nocapture
```

[The fixture](../crates/moonframe-rune/src/tests/motion/identity.rs) samples
Rune's animated element fills at 120 simulated steps per second. On prepend,
the new row and avatar showed green channel 27/255 in the positional build
and 255/255 with identity. The continuing row and avatar both went from
150 to 160 over the interrupted reorder step for explicit and semantic keys,
then settled to zero. All 38 focused tests passed, including a row click
during motion, a child click, Enter on the moving editor, focus release,
a partial refill, two independent inboxes, anchoring and edge clicks.
The ignored replay ran separately. The unrelated scale study stayed ignored.

The timed loop alternates two permutations of 36 synthetic rows, including
the Luau update, checked view and one headless Rune frame. Each run discards
40 warmup updates and prints ten means of 40 updates. These unoptimized
CPU timings include scheduling noise from concurrent builds. They do not
measure GPU presentation, display latency or a release frame budget.

The original comparison predates the editor storage fix.
Each series ran positional/keyed, keyed/positional, then repeated that order
on the same Mac. Values below are medians of all 40 batch means per build.

| Series | Positional ms/update | Keyed ms/update |
| --- | ---: | ---: |
| Concurrent builds | 6.458 | 5.183 |
| Repeat with process timing | 3.563 | 3.798 |

Scheduling varied enough to reverse the difference. The repeat also used
`/usr/bin/time -p TEST_BINARY --exact tests::motion::identity::replay --ignored --nocapture`
on each saved Cargo test executable. Median user + system CPU time for
the whole process including setup and warmup rose from 1.850 to 1.925 s
(about 4%). Treat this as a correctness change with measurable cost.
The timed list has unique semantic keys. It does not price the extra
parent for anonymous rows or long IDs.
