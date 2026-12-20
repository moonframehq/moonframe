# Component startup replay

[Track 7](v2-track7-cold-start.md) measured roughly 15 ms in the starter's
source stage. This replay uses a synthetic library of similar size.

## Integration

- `Workspace::reload_using` and watcher preparation already call
  `Library::read`. After `Roots::entries` resolves overrides,
  `component/sources.rs` splits the sorted map into contiguous batches.
  At 48+ files it uses up to `min(available_parallelism, files / 24, 8)`
  readers including the caller. Missing worker results fall back locally.
  Read errors stay attached to their paths. Small libraries and
  `Library::with` overlays stay serial. Features still filter the winning
  source, and every load reads current text.
- In `workspace/load/parallel_meta.rs`, when style loading or a previous
  VM compiled the prelude, workers install that chunk and their batch's
  cached sources before evaluating the first definition. An early `use`
  can then reuse a later job's code. On a prelude miss the existing
  per-job path runs. The caller still receives compiled chunks.
- Only `vm::CachedChunk` from this process, keyed by exact source text,
  crosses threads. No bytecode file is accepted. A persistent precompiled
  catalogue would need trusted compiler provenance and versioning.
  Evaluated metadata also depends on imports, features, translations and
  stylesheet names. We keep fresh evaluation and the existing watcher
  snapshot checks. No Lua state or metadata is shared across openings.

## Reproduce

From the repository root with dependencies cached, run

```sh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/core CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
rail=/Applications/Sheprd.app/Contents/MacOS/sheprd
"$rail" chat rail run --name StartupReplay -- cargo test --offline --locked \
  -p moonframe-core --lib --release component_startup_replay -- --ignored --nocapture
"$rail" chat rail run --name StartupTests -- cargo test --offline --locked \
  -p moonframe-core --lib --release -- component::sources:: component::tests:: \
  watcher_seeds_only_exact fresh_sandboxes_keep failures_stay_with_their_own \
  warm_metadata_rechecks parallel_metadata_preserves same_length_component_replacement \
  prepared_catalogue_uses_latest a_component_behind_a_feature deferred_catalogue_isolates
```

## Evidence

Apple M1 Ultra, 20 logical CPUs, Rust 1.100.1, release. The ignored test
generates 248 files (1,724,000 bytes), 124 forward imports, a stylesheet
and a shell. Each trial starts a blank deferred-preview workspace and
times its first `reload_stages`. A test-only thread-local switch selects
serial reads and the old parallel metadata path in the same binary.
Order alternates for 21 measured pairs per cache state after one warm-up
pair. Every trial checks full component equality, order and diagnostics.

Median milliseconds, baseline → optimized, final run

| Caller Luau cache | Discovery + sources | Catalogue + rules | Entire workspace load |
| --- | ---: | ---: | ---: |
| Cleared each trial | 7.413 → 5.064 | 13.110 → 12.756 | 21.892 → 20.901 |
| Retained | 8.123 → 4.834 | 7.941 → 4.503 | 17.693 → 10.139 |

Stage medians are independent. Concurrent builds affected timing. An earlier
development run measured 30.720 → 29.916 ms cold and 23.956 → 16.576 ms warm
overall. The small cold catalogue difference may be noise. Warm gains depend
on import order and cache residency. Filesystem pages were warm. Discovery
remains serial and workspace loading remains synchronous. This measures
neither process launch nor first presentation on GPUI or Rune.
