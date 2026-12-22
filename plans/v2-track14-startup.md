# V2 Track 14 · Starter cold startup

## Scope

Base `a0abe8624` already contains `0e8eb6062`. Component reads run in
parallel and metadata workers reuse exact-source compiler output. The old
[Track 7](v2-track7-cold-start.md) serial source timings are historical.
The [component replay](perf-startup.md) covers synthetic inputs.

This increment measures the shipped `app/` through the shared
`Workspace::open_for_window` path. It splits three previously combined
intervals in the existing opt-in startup trace.

| Interval | Work included |
| --- | --- |
| `component_discovery` | Resolve winning component paths and collect ordered names |
| `read_filter_words` | Read sources, apply feature filters and attach translations |
| `component_metadata` | Evaluate the deferred-preview catalogue and collect worker output |
| `component_rules` | Merge component rules into the stylesheet |
| `mod_discovery` | Clear deferred records and discover mod folders |
| `mods_instances` | Load modules and existing instances, remove departed mods |

The remaining intervals cover setup, style and words, scopes, shell and
settling. Each duration is calculated within one process before aggregation.
Profiling adds stderr writes. The separate timing pass disables startup
logging and excludes verification from each child timer.

## Reproduce

Run from the repository root on macOS or Linux. Keep the same checkout,
Starter sources, target, release profile and machine throughout.

```sh
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
bench=scripts/explorer/physical-bench
out=$(mktemp -d /tmp/moonframe-startup.XXXXXXXX)
python3 -B "$bench/test_starter_startup.py"
cargo test --locked -p moonframe-core --example starter_startup
cargo test --locked -p moonframe-core --lib -- \
  perf::startup parallel_metadata warm_metadata same_length_component_replacement \
  prepared_catalogue_uses_latest
cargo build --locked --release -p moonframe-core --example starter_startup
cp "$CARGO_TARGET_DIR/release/examples/starter_startup" "$out/baseline"
python3 -B "$bench/starter_startup.py" "$out/baseline" \
  --profiles 10 --pairs 40 > "$out/profile.json"
```

Inspect the stage profile before choosing a candidate. Keep this
instrumentation and example unchanged on both sides. After implementing
a candidate, build again and freeze a separate executable.

```sh
cargo build --locked --release -p moonframe-core --example starter_startup
cp "$CARGO_TARGET_DIR/release/examples/starter_startup" "$out/candidate"
python3 -B "$bench/starter_startup.py" "$out/baseline" \
  --candidate "$out/candidate" --profiles 10 --pairs 40 > "$out/comparison.json"
cargo fmt --check -p moonframe-core
cargo clippy --locked -p moonframe-core --example starter_startup -- -D warnings
just check-file-size
just check-sorted
```

Each pass discards one warm-up per binary, then alternates AB/BA order.
Every child starts with fresh process-local caches, dark appearance,
`messaging` enabled, `en-US`, no persistence, no user layers and no
running providers. Filesystem pages may be warm. A full reload follows
the cold evidence check in the same process.

The driver rejects changes in inputs, binaries, ordered catalogue metadata,
module/import membership, view counts, shell projection and outgoing
targets across runs. Cold and reload evidence are compared independently.
Diagnostics, missing views and truncated projections fail the sample.
The evidence is a same-build-family comparison of core work. Debug
representations can change across Rust or Moonframe versions.

## Reading the result

- `launch_to_open_ack` measures parent spawn through receipt of the
  child's one-byte acknowledgement. It includes process loading, scheduling
  and the pipe handoff.
- `open` measures the child call to `open_for_window`. `reload` measures
  the subsequent full reload. Neither includes evidence serialization.
- `candidate_minus_baseline` uses signed differences within each pair.
  Negative values are faster. Report median and nearest-rank p95/p99,
  sample counts and machine load. At 40 trials p99 is the maximum.
- GPU commit and hardware presentation remain `null`. This headless
  experiment has no toolkit, native window, compositor or display.
  A later authorized native run must measure command-buffer commit and
  positive drawable presentation separately.

## Initial headless baseline

On 21 December 2026, a 20-core Apple Silicon Mac running macOS 27.0.1
ran this release example with 40 fresh processes and 10 instrumented
profiles. Other builds ran concurrently. One-minute load averaged 43.9
at the start and 41.0 at the end.

| Stage | Median | p95 | p99 |
| --- | ---: | ---: | ---: |
| Launch to loader acknowledgement | 73.88 ms | 96.81 ms | 114.20 ms |
| Open | 62.79 ms | 80.80 ms | 84.77 ms |
| Reload | 40.84 ms | 51.62 ms | 109.97 ms |

Component metadata took 30.45 ms at the median in the instrumented runs.
Repeat on an idle host before choosing an optimization. This measures
the loader alone. GPU commit and presentation remain unmeasured here.
