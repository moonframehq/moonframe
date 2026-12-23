# V2 Track 24 · Native startup budgets

Base `20b90cfb4` already has parallel source reads and metadata evaluation.
[Track 7](v2-track7-cold-start.md) saw about 4.65 ms before workspace load
in minimal Rune, including locale setup. That interval did not isolate ICU.
[Track 14](v2-track14-startup.md) measured Starter, a different workload.

The candidate changes only `moonframe-core/src/words.rs`. Empty libraries,
workspace defaults and metadata worker snapshots constructed ICU number
formatters even for the minimal Tick window. Each snapshot now constructs
Formats on first `ui.number` or `ui.date`. Clones share it. Fluent, user locale
selection, reload and worker isolation are unchanged. The first formatting
call can now pay setup cost. The loader measurements below show no clear
end-to-end speedup. Native verification remains open.

## Local loader measurements

Both workloads passed the loader regression limits in 60 paired release
runs each. Times measure process launch to open acknowledgement in ms.

| Workload | Baseline p50 | Candidate p50 | Baseline p95 | Candidate p95 |
| --- | ---: | ---: | ---: | ---: |
| Minimal | 9.75 | 9.97 | 13.78 | 13.96 |
| Starter | 64.96 | 65.50 | 69.83 | 73.07 |

This run did not measure first presentation, input or idle frames. The
physical GPUI and Rune checks below are still required for those claims.

## Reproduce

Use the same idle machine, checkout, release flags and warmed target for
both variants. Freeze separate executables before and after the words.rs
change, keeping all profiling hooks on both sides. Run from the repo root
with `out` pointing to a private scratch folder containing the two binaries.

```sh
b=scripts/explorer/physical-bench
python3 -B "$b/test_starter_startup.py"
python3 -B "$b/test_startup_budget.py"
cargo test --offline --locked -p moonframe-core --lib -- words:: perf::startup
# Build each variant with the same command, copying the example after each.
cargo build --offline --locked --release -p moonframe-core --example starter_startup
for app in minimal starter; do
  flag=
  if [ "$app" = minimal ]; then flag=--minimal; fi
  python3 -B "$b/starter_startup.py" "$out/base" --candidate "$out/candidate" \
    $flag --profiles 20 --pairs 60 > "$out/$app.json"
  python3 -B "$b/startup_budget.py" --loader "$out/$app.json"
done
```

Fresh processes can share warm filesystem pages. The headless driver checks
equal cold and reload work, including the Tick button in minimal mode.
Compare the instrumented workspace_setup and style_words intervals separately
from uninstrumented open, reload and launch_to_open_ack (one byte received
by the parent). Loader evidence has no frame, GPU, presentation or idle data.

## Physical Mac only

Use an isolated, already awake, unlocked physical test Mac with permission
to open windows. Never run this on a working desktop. Use release
`-p moonframe-app --bin moonframe` builds, default for GPUI and
`--no-default-features --features rune` for Rune. Preserve each binary
before building the next. The output directory must be new.

```sh
python3 -B "$b/native_startup.py" --dedicated-physical-mac --pairs 10 \
  --baseline-gpui "$out/gpui-base" --gpui "$out/gpui" \
  --baseline-rune "$out/rune-base" --rune "$out/rune" --out "$out/physical"
python3 -B "$b/startup_budget.py" --native "$out/physical/native.json"
```

Both probes discard a warm-up pair and alternate AB/BA. The native probe
includes logging and Metal interposition. Times start at spawn.

- `workspace_loaded_ms` is the child's load mark. `MOONFRAME_STARTUP_LOG=1`
  records first element build completion. `MOONFRAME_STARTUP_BUTTON=Tick 0`
  additionally requires a clean, untruncated shell with an enabled local
  button of that name. The check dispatches nothing.
- `first_gpu_commit_ms` measures first drawable commit return, even before
  mapping. `shown_commit_ms` measures commit return for the first drawable
  with positive presentation time. The CPU can record that return after GPU
  completion or even presentation. The probe checks that commit **began**
  after control readiness and before the drawable's successful GPU end,
  which defines `first_usable_frame_ms`. This is a single-window rendering proxy.
  `first_positive_present_ms` uses calibrated Metal presentation time.
  Verify real input and visibility separately on both hosts.
- After three seconds to settle, count distinct idle drawable sequences
  acquired, committed or presented in six seconds, including empty attempts.
  This measures Metal activity only. Confirm no CPU-only redraws separately.

The checker recomputes p50 and nearest-rank p95/p99 from at least ten pairs.
Exit 2 means invalid evidence, 1 a budget miss and 0 a pass within scope.
Provisional regression limits are paired median increase above the larger of
5% or 0.25 ms and p95 increase above the larger of 15% or 1 ms. Native also
requires candidate p50 and p95 below 100 ms for first commit, usable frame
and positive presentation on **both** backends, with zero candidate idle
frames in every trial. At ten pairs p95 and p99 are the maximum.
