# Moonmail Benchmarks & Continuous Soak Harness

Moonmail includes two clean-room automated regression harnesses under
`crates/moonmail-bench/` and `scripts/`:

1. **Latency & RSS Baseline-Compare (`scripts/bench_compare.py` + `moonmail-bench run`)** —
   gates click-select latency (`p50`/`p95`), list-page latency, FTS5 search
   latency, folder-switch latency, and RSS memory footprint against a saved
   baseline JSON.
2. **Local Continuous Soak Harness (`scripts/soak.py` + `moonmail-bench soak-driver` + `moonmail-test-maild`)** —
   runs real local IMAP TLS syncs, SMTP TLS deliveries, reads, FTS5 searches,
   folder switches, and rest plateaus while sampling OS RSS over time and
   enforcing flat-line memory growth (`< 5%/hr`).

> **Honest limitation:** Both harnesses run against deterministic synthetic
> corpora (`moonmail-bench` / `moonmail-test-maild --seed-corpus`). They catch
> storage, MIME, FTS5, sync, and Rust-side memory regressions reliably in CI
> and local development, but they do not replace real-account multi-hour GUI
> testing (WebKit/GPUI textures, remote provider quirks, or million-message
> archives). See [click-latency.md](click-latency.md) for full end-to-end
> click-to-pixels GUI benchmarks.

## 1. Regression-Gated Latency & Memory Benchmark

### Run a benchmark and write JSON + Markdown

```sh
cd apps/moonmail
python3 scripts/bench_compare.py \
  --label main-run1 \
  --messages 2000 \
  --out target/bench/main-run1.json
```

This runs `moonmail-bench run` in `--release` mode, writes
`target/bench/main-run1.json` and `target/bench/main-run1.md`, and prints a
Markdown summary covering:
- `click_select_ms` (overall plus `plain`, `html`, and `large` breakdown):
  `Archive::detail` + `FileBlobs::get` + `StalwartParser::parse` +
  `Archive::correspondence`
- `list_page_ms`: `Archive::page` across folders and sort orders
- `search_ms`: `parse_query` + `Archive::prepare_predicate` + `Archive::page`
- `folder_switch_ms`: `Archive::mailboxes` + `Archive::page`
- `memory_mb`: `start_mb`, `peak_mb`, and `rest_mb` (process RSS/PSS in MiB)

### Create a conservative worst-of-N baseline

Run three passes on `main` and merge the worst (highest) values of each metric
into a single baseline JSON:

```sh
cd apps/moonmail
python3 scripts/bench_compare.py --label run1 --out target/bench/run1.json
python3 scripts/bench_compare.py --label run2 --out target/bench/run2.json
python3 scripts/bench_compare.py --label run3 --out target/bench/run3.json
python3 scripts/bench_compare.py \
  --merge target/bench/run1.json target/bench/run2.json target/bench/run3.json \
  --label baseline \
  --out target/bench/baseline.json
```

### Compare a PR build against a baseline

```sh
cd apps/moonmail
python3 scripts/bench_compare.py \
  --label my-pr \
  --compare target/bench/baseline.json
```

Re-evaluate an already-captured JSON report without re-running:

```sh
python3 scripts/bench_compare.py \
  --report target/bench/my-pr.json \
  --compare target/bench/baseline.json
```

### Default Regression Thresholds

`scripts/bench_compare.py --compare` exits with code **1** and prints one
`FAIL` line per regressed metric when:
- Any tracked latency `p50_ms` or `p95_ms` exceeds the baseline by **both**
  `> 10%` (`--latency-pct 0.10`) **and** `> 2.0 ms` (`--latency-floor-ms 2.0`).
- Any memory checkpoint (`start_mb`, `peak_mb`, `rest_mb`) exceeds the baseline
  by more than `max(5%, 25 MiB)` (`--memory-pct 0.05 --memory-floor-mb 25.0`).

Verify the comparison logic itself at any time with:

```sh
python3 scripts/bench_compare.py --self-test
```

## 2. Continuous Local Soak Harness

`scripts/soak.py` starts a fresh ephemeral `moonmail-test-maild` on loopback
ports (`--ephemeral-ports --seed-corpus N --no-idle`), then drives
`moonmail-bench soak-driver` through repeating cycles of:
1. **Deliver & Sync:** submits synthetic messages from `bob@moonmail.test` to
   `alice@moonmail.test` over SMTP implicit TLS, then syncs `alice@moonmail.test`
   over IMAP implicit TLS and drains the FTS5 search index.
2. **Read:** opens messages (`detail` + blob read + MIME parse +
   correspondence).
3. **Search:** executes FTS5 search queries and opens top matches.
4. **Folder switch:** lists mailboxes and pages through every folder.
5. **Rest:** pauses so transient allocations settle into measurable rest
   plateaus.

Meanwhile, `soak.py` samples the driver's OS RSS (or PSS on Linux) continuously,
writes `target/bench/<label>.soak.json` and `.soak.md`, and gates:
- Start RSS ceiling (`--max-start-mb`, default `256 MiB`)
- Peak RSS ceiling (`--max-peak-mb`, default `384 MiB`)
- Final rest RSS ceiling (`--max-rest-mb`, default `320 MiB`)
- **Flat-line growth rate:** compares the median RSS of the last rest phase in
  the first half of the run against the final rest phase, linearly annualized to
  `%/hr`, failing when growth exceeds **5.0%/hr** (`--max-growth-pct 5.0`).

### Quick local soak check (~25 seconds)

```sh
cd apps/moonmail
python3 scripts/soak.py \
  --label quick-check \
  --seconds 24 \
  --cycle-secs 8 \
  --seed-corpus 150
```

### Extended soak run (30 minutes or 2 hours)

```sh
cd apps/moonmail
python3 scripts/soak.py \
  --label soak-30m \
  --minutes 30 \
  --cycle-secs 120 \
  --seed-corpus 1000
```

### Re-evaluating a saved soak report

```sh
python3 scripts/soak.py --report target/bench/soak-30m.soak.json
```

### Break-check verification (proving the harness catches leaks)

`--break-check` injects a deliberate leak (`--leak-kb-per-read 256` KiB retained
per opened message in `soak-driver`), runs the full `moonmail-test-maild` +
`soak-driver` pipeline, and **asserts that `FAIL flat_line` fires**:

```sh
cd apps/moonmail
python3 scripts/soak.py --break-check
```

It exits `0` only if the harness caught the deliberate leak (`BREAK-CHECK
PASSED`) and exits `1` if the leak went undetected. You can also verify the
flat-line math offline via `python3 scripts/soak.py --self-test`.
