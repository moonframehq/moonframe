# Cabinet vs macOS Finder · PR #442

[Case study](https://moonframe.dev/benchmarks/finder/) · [Data directory](../../website/site/benchmarks/finder/)

## What each file measures

- `selection.csv`: macOS Finder 27.2 vs Cabinet at `6ce0929f` (release,
  GPUI). The measurements predate the rename: the CSVs label Cabinet
  `Moonframe`, and the measured revision used `examples/finder`. The first complete pair, Apple then Moonframe,
  30 measured clicks per app. Run order is a confounder.
- `before-after.csv`: a **separate** experiment, `7d94d312`, `6ce0929f`,
  `6ce0929f`, `7d94d312`. 30 clicks per block. Same size fixture. The earlier build scanned up to
  4,000 entries and only displayed 400. The original probe used the same
  coordinates, threshold and presentation clock, with an implicit mouse
  modifier state; the comparison with Apple explicitly clears modifiers.
- `pilot.csv`: original exploratory runs of 15 selections per condition, including
  a temporary variant that skipped preview requests in List view.
- `interrupted.csv`: **not part of the reported comparison**. The first
  attempt's reverse pair completed Moonframe but timed out after 14 samples
  in Finder, including a 41-second stall. A display-awake retry in the same
  guest stalled and was stopped after six clicks. A fresh guest with a shorter
  15-click target also timed out after four clicks. These unpaired blocks are
  saved by attempt without attributing the stalls to Finder or to the VM.
- `provider.csv`: recorded host benchmark summaries in milliseconds. Blank
  fields weren't measured. These are not individual click samples.

Run `python3 scripts/finderbench/summarize.py` to check block completeness
and calculate the median and nearest-rank p95 from the matched blocks. Each
CSV preserves capture order. Samples are reported to 0.01 ms; there is no
outlier trimming. Don't pool the two experiments or compare the provider
clock to Apple's screen timestamps.

## On-screen recipe

Use a disposable, unlocked macOS VM **only**. The probe posts real mouse
clicks, needs Accessibility and Screen Recording permission, and assumes a
single Retina display. Do not run it on a desktop in use. We used an Apple
M4 Max host, a macOS 27.2 guest (26B123), four vCPUs, 8 GiB and 2560 × 1440
pixels at 2×. Both applications used the same 10,000 local files in List
view with the preview pane closed. The windows and row heights differed.

1. Build `cargo build --locked --release -p moonframe-app --bin moonframe`.
   In the VM, create a scratch directory, copy in `target/release/moonframe`
   and `selection.swift`, and copy `apps/cabinet` as `cabinet` with the
   contents of `app/components/` merged into `cabinet/components/`.
2. In that scratch directory, run the following once in the guest:

   ```sh
   swiftc -parse-as-library selection.swift -o selection
   mkdir data
   for i in {0..9999}; do echo hello > "data/item-$i.txt"; done
   printf '\nstart = "%s/data"\n' "$PWD" >> cabinet/providers/fs/provider.toml
   open data
   ```

3. Use Finder's List view. Start the example with `./moonframe --no-user cabinet`
   when it's that app's turn. Put the tested window in front, with the list at
   the top and the target row unselected. Give the app at least three seconds
   to settle. Check the click and reset points land on two ordinary file rows,
   not labels, buttons, or folders. The capture rectangle must be blank row
   background, away from text, and turn blue when the target is selected.
4. From the VM agent (without changing focus), run one block:

   ```sh
   ./selection 608 270 500 265 100 10 30 > block.csv
   ```

   Arguments are click x/y, capture left/top/width/height in points, and
   repetitions. A reset click goes 40 points below the target. Adjust for
   other layouts. The output columns are sample, milliseconds, percent of
   pixels changed. Record the block and app separately. Run both orders as
   above, restarting Moonframe between its two blocks. A failed reset or
   incomplete block is a setup failure: inspect the screen before retrying.

The timer starts at `CACurrentMediaTime()` just before the mouse-down event.
It stops at the first complete ScreenCaptureKit frame's presentation timestamp
where over 3% of pixels differ from the unselected baseline by more than 45
in the green channel. The reset must restore the region to under 0.3% changed.
The minimum requested frame interval is 1/120 s, **not** a claim of 120 Hz
capture or rendering. This measures guest event delivery through composition,
not physical display latency. Virtualization and capture can add substantial
jitter; these are descriptive results, not a hardware ranking.

## Provider and Luau recipe

Run `just finderbench` on the host for the current implementation. The
benchmark grows a temporary directory, then times one scan + index build,
100 cached snapshot constructions (mean), and one filename filter per size.
For small text previews it measures request dispatch through receipt and
handling of the worker result. For selection it sends `move-down` to the
actual browser mod and evaluates the views without a display. It discards two
warmups each, keeping 30 previews and 40 selections. The recorded harness
uses the upper middle and nearest-rank p95. Scan timings are not cold-disk
measurements; the files were just created.

The historical preview measurements came from a temporary release test at
`7d94d312`: 32 sequential small-file preview calls to `Provider::receive`
with a no-op host event sink, two warmups excluded. That synchronous path
also rebuilt a truncated listing and queried disk space. The inputs and
harness differ from `just finderbench`; the old run only retained summaries.
Neither provider experiment measures macOS Finder internals.
