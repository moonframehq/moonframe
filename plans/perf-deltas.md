# Incremental native provider collections

Keep a `moonframe_providers::collection::Collection` on the provider worker
for each ordered stream. It starts empty at revision 0. Publish only successful
results through the existing native `Handle`. For example, with a handle
named `host` in a function returning `Result<(), Rejected>`:

```rust
use moonframe_core::Data;
use moonframe_providers::collection::{Collection, Edit, Rejected};

let mut rows = Collection::default();
host.publish(rows.reset(0, 10, [("a".into(), Data::Integer(1))])?.into());
let next = rows.apply(10, 11, [
    Edit::Update { key: "a".into(), value: Data::Integer(2) },
    Edit::Append { key: "b".into(), value: Data::Integer(3) },
])?;
host.publish(next.into());
```

Each result is an independent core `SharedList` converted to `Data::VirtualList`.
For a nested field use `Data::map([("rows", Data::VirtualList(next))])`.
Latest-only delivery may skip any number of revisions. A list revision is
independent of the worker cancellation token passed to `Handle::publish_revision`.
The native API, WIT and Luau data access stay unchanged. No delta crosses the wire.

- Apply edits in order. Insert and move use zero-based final positions.
  Remove, move and update require an existing key. Keys are unique and private
  to the index. Include IDs in row values when the view needs them.
- Each batch must name the exact local base and a strictly newer target.
  Gaps are valid for coalesced changes. On rejection nothing changes. Capture
  `rows.revision()`, fetch authoritative data, then call `reset(captured, newer, items)`.
  Retry if the local base advanced during the fetch. Start a new collection
  for a new revision namespace.
- Snapshots share unchanged rows. Keep nested virtual sources immutable.
  A sparse edit copies the directory of 256-row pages and row handles in
  touched pages. Inserts and removals shift the suffix, moves shift the
  intervening range. Prefer reset for extensive reordering. Retaining old
  lists keeps their pages alive. Dropping the last reference to a large
  replaced snapshot can still free many rows on the dropping thread.

## Repeat the synthetic replay

```sh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/core CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
S=/Applications/Sheprd.app/Contents/MacOS/sheprd
"$S" chat rail run --name Delivery -- cargo test --locked -p moonframe-providers --lib -- collection:: publication:: latest:: publish_passes_virtual_list
"$S" chat rail run --name Replay -- cargo test --locked -p moonframe-providers --lib --config profile.test.package.moonframe-providers.opt-level=3 collection::tests::replay_sparse_vs_reset -- --ignored --nocapture
```

Apple M1 Ultra, provider crate at opt-level 3 in the test profile, dependencies
at test defaults. Both paths ran back to back in one process with 100,000
integer rows and decimal string keys. Two warmups precede 20 timed samples
per path. Each sample changes one row, publishes through a latest-only handle,
drains the wake, reads the changed value and releases the previous snapshot.
The replay checks every final value outside timing.

| Operation | Median | p95 |
| --- | ---: | ---: |
| Full keyed reset | 14.893 ms | 17.827 ms |
| One keyed update | 3.917 µs | 5.791 µs |

The baseline rebuilds all keys, rows and the index using the same collection
API. This measures provider work with synthetic inputs under concurrent build
load. It does not measure a prebuilt list swap, actual frame time, Luau,
rendering, network traffic or structural edit throughput.
