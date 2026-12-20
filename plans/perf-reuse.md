# Checked row reuse in Code View

[Code View](../app/components/code-view.luau) now uses `pure_rows(line)`
for scrolling views with over 500 lines. Inline lines still build directly.
This generalizes [Conversation List's strategy](checked-rows.md) as a
private builder decorator. Moonframe disables `require` and `use` loads
catalogue components. Keeping the factory local preserves single-file
packages, generated types and the isolated conversation fixtures.
Conversation List keeps its existing opt-in and adaptive layout behavior.
There is no cross-file helper import or runtime change.

Wrap only a private, deterministic builder that creates a small tree of
fresh plain tables with scalar leaves. Pass the list ID, numeric index,
then every builder argument. Never wrap an app callback. Code View reads
the line on every call and passes text, displayed number, highlight,
gutter digits and visibility, syntax, event, destination and listed flag.
The helper compares all positions including nils. Non-scalars bypass
admission. Each builder in each VM shares two 64-call windows across its
lists, with up to 16 arguments and 4 KiB of input strings including list
ID per entry. Switching to inline or empty drops that ID. These limits
bound entries and input bytes, not VM overhead or process memory.

The first encounter stores a private snapshot. A repeat builds a fresh
tree and recursively freezes it before exposure. Rows carrying a mod
source line stay fresh on admission. A third identical read can return
the same tree, allowing the normal checked reader to transfer its node.
Large windows and competing lists can evict one another. Purity and
bounded output are builder contracts, not inferred from arbitrary Luau.

## Synthetic replay

Run from the repository root. The baseline is the original component at
742d1fd7d. Without CODE_VIEW_BASELINE the ignored test bypasses the
decorator in the current source for an isolated comparison.

```sh
export CARGO_BUILD_JOBS=3 CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo test --locked -p moonframe-core --test pure_rows --test relay_runtime
baseline=$(mktemp)
git show 742d1fd7d:app/components/code-view.luau > "$baseline"
CODE_VIEW_BASELINE="$baseline" cargo test --locked -p moonframe-core --test pure_rows -- --ignored --nocapture
```

[Replay and regressions](../crates/moonframe-core/tests/pure_rows.rs)
use isolated workspaces. The replay alternates order in one process,
checks that each publication ran a view and compares all 64 visible
nodes after each pair. Times cover Workspace::set_host on an M1 Ultra
in the unoptimized test profile with concurrent builds. Ten warmups,
100 timed pairs per case, nearest-rank p50 / p95 in ms.

| Visible updates | Original | Reuse |
| --- | ---: | ---: |
| None changed | 2.683 / 3.825 | 0.303 / 0.373 |
| Every fourth line changed | 2.669 / 10.007 | 0.986 / 2.052 |
| All changed | 2.662 / 3.105 | 2.918 / 3.306 |

Full churn still costs about 10% more at the median. It pays for the
lookup and snapshot without getting a hit. The partial baseline tail
was noisy. These are warm CPU timings only. No release, RSS, layout,
GPU or display measurements. The tests separately check allocation
identity, expired windows, mutable inputs, clicks after scrolling and
dispatch between owners sharing a list ID.
