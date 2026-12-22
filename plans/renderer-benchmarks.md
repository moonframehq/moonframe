# Rune and GPUI benchmark archive

14–17 December 2026 · Moonframe framework experiments

See the [v2 retrospective outline and figures](v2-retrospective.md).
Start with [comparison data](../scripts/explorer/tables/comparisons.csv) for charts,
[the evidence manifest](../scripts/explorer/tables/evidence.sha256) for file
integrity and [the measurement kit](../scripts/explorer/README.md) for the
commands. The [framework review](framework-progress.md) explains why these
workloads matter. The experiments exercise the same Luau framework through
both rendering backends. Each study has its own builds and timing boundaries.

## Which result belongs in which post?

### 1. How a virtual list asked for 240,000 points of rows

[Folder experiment](interaction-postmortem.md) · [All stages](interaction-measurements.md) ·
[Control patches](../scripts/explorer/controls/) · [Build hashes](../scripts/explorer/raw/builds.sha256)

Open a folder of 10,000 empty files. Stop at the first changed child-name region
on the guest screen. Each number below is a warm median in milliseconds.
Keep each row in a separate panel. The two-window runs also check that the
other window stays collapsed.

| Campaign | GPUI | Rune | Warm openings per host |
| --- | ---: | ---: | ---: |
| [First Finder reference](../scripts/explorer/expansion-ms.csv) | 79.155 | 116.400 | 20 |
| [Viewport and dispatch fixes](../scripts/explorer/raw/visible.csv) | 92.240 | 106.155 | 20 |
| [Worker replacement, after](window-attribution.md) | 63.896 | 42.271 | 10 |
| [Native timing, after](host-latency.md) | 78.069 | 58.151 | 10 |
| [Reader, after](reader-cost.md#what-reached-a-screen) | 64.4935 | 50.0305 | 10 |

Finder's 79.805 ms belongs only with the first row. Finder drew different
metadata and icons. No Finder run accompanied the fixes. In the second
campaign Rune went from 123.800 to 106.155 ms, but its p95 went from 125.450
to 127.800 ms. Show both tails and reverse run orders. For the last three
rows use the [matched openings](inspection-latency.md). The reader result
has a 13.3725 ms median paired GPUI minus Rune gap. Subtracting unpaired
medians gives a different number.

### 2. What does a fast click look like?

[First pixel](first-pixel.md) · [Traces](../scripts/explorer/raw/live/first-pixel.jsonl) ·
[Matched statistics](../scripts/explorer/raw/live/first-pixel.csv) ·
[Experimental patch](../scripts/explorer/presentation/color-motion.patch)

Click a selection in a 10,000-row virtual list. Four launches and eight clicks
per arm gave 128 transitions. Exclude the first click of each launch for
the 28 observations per arm below. Values are median / nearest-rank p95,
in ms, from posting a click to the guest compositor sample.

| Release build | First changed pixel | Target color threshold |
| --- | ---: | ---: |
| GPUI | 40.921 / 53.061 | 40.921 / 53.061 |
| Rune | 28.288 / 47.011 | 187.814 / 261.778 |
| Rune control, spring on | 28.942 / 39.280 | 187.665 / 222.614 |
| Same binary, spring off | 29.225 / 40.506 | 29.225 / 40.506 |

Show first change and threshold on the same time axis. Rune changed first
in 26 of 28 stock pairs. Only the last two rows isolate the animation.
Turning off the spring advanced the threshold by a paired median 155.3095 ms
and shifted first response by +0.0305 ms. Production settings stayed unchanged.
The threshold is an RGB gate. The capture can miss intermediate frames.
[Physical display clocks](physical-display.md) measured available refresh
cadence separately. Physical input-to-photon time remains unmeasured.

### 3. How much does inspection cost?

[Startup and idle](presentation-study.md) · [Active traces](../scripts/explorer/raw/live/first-pixel-active.jsonl) ·
[Component capture](live-capture.md#measurements) · [Editor](source-files.md)

Keep granting access, actively querying, capturing and replaying separate.

- In the [grant study](../scripts/explorer/raw/live/presentation-release.csv),
  16 launches and 96 clicks measured startup, idle wakeups and target
  color. Warm paired threshold changes were −0.3025 ms on GPUI and
  −0.1395 ms on Rune. No queries ran during these clicks.
- In the [active study](first-pixel.md#active-explanations-during-clicks),
  64 clicks included 32 with three explanations each. All 96 agreed with
  their queries. Warm first-change differences were +1.3255 ms on GPUI
  and −3.793 ms on Rune. Both directions occurred in 14 pairs per host.
  Two launches per condition cannot establish negligible overhead.
- For a selected file, capture fell from 3,750.042 to 45.750 µs in GPUI
  and 3,830.458 to 47.750 µs in Rune between the original repeat and
  final picker build. These are nearest-rank p50 values over 30 direct
  calls per host in unoptimized builds. The timer excludes picker input.
  [First recordings](capture-hosts.md) and [later samples](../scripts/explorer/raw/live/capture-hosts.csv)
  retain replay, idle time and slow observations.

### 4. Where did Save spend its time?

[Stage study](incremental-reload.md) · [GPUI samples](../scripts/explorer/tables/incremental-gpui.csv) ·
[Rune samples](../scripts/explorer/tables/incremental-rune.csv) · [Binary identifiers](../scripts/explorer/raw/live/reload-builds.sha256)

Draw three before-and-after charts with separate clocks. Each pair below
uses a shell-only edit and reports median milliseconds.

| Clock | Full | Incremental | Observations per arm |
| --- | ---: | ---: | ---: |
| Release core, read through settle | 65.521 | 0.233 | 16 |
| [GPUI](incremental-gpui.md), shortcut to inspector observation | 400.937 | 226.616 | 8 |
| [Rune](incremental-rune.md), shortcut to changed frame | 201.051 | 15.949 | 16 |

Core reused the catalogue and rules that consumed a median 90.55% of full
reload time. Its roughly 281× ratio excludes the window. GPUI and Rune are
unoptimized headless tests with different schedulers and endpoints. GPUI
retains a 120 ms debounce, often over 200 ms under its test scheduler.
Rune's slowest incremental Save took 152.484 ms. Neither host's result
measures a displayed pixel. Mixed changes and manual reloads still take
the full path. The [15 conflict trials](review-session.md#follow-the-receipt-to-the-tree)
show why a write receipt alone cannot establish which version appeared.

The [single-mod experiment](module-reload.md) has two independent
release recordings. Each kept 16 pairs after four warmups. The first
medians were 121.076 ms full and 1.296 ms incremental. On repeat they
were 98.488 and 1.020 ms. Chart `module-reload` by run and retain the
order in [run one](../scripts/explorer/raw/live/module-reload-inbox-v1.csv)
and [run two](../scripts/explorer/raw/live/module-reload-inbox-repeat-v1.csv).
These are shared core costs. The subsequent [guarded loader](module-watch-core.md)
has its own [release recording](../scripts/explorer/raw/live/module-reload-inbox-guarded-v1.csv).
Its medians were 85.347 ms full and 0.793 ms incremental in the same run.

The [native watcher comparison](module-watch-native.md) uses the same
authored Files edit and fixed debug binaries. Select `module-watch` in
the [chart data](../scripts/explorer/tables/comparisons.csv) or use
[all 32 operations](../scripts/explorer/tables/module-watch.csv).
Keep native apply and undo separate. Event to start dominated the
incremental GPUI timing. The shorter Rune interval includes a manual
frame advance immediately after wake. See the study before charting.

### 5. Can an agent explain a highlight and verify a change?

For the [selection experiment](selection-reasons.md) chart update, query
and explanation separately. Each `selection` series has 64 warm samples
in the shared core. The [source](../scripts/explorer/raw/live/selection-costs.csv)
preserves run order. The [24 native observations](../scripts/explorer/raw/live/files-revisions.csv)
are a separate correctness trace. On 241 → 239 both hosts retained the
prior Files revision at first. GPUI reported 239 points, Rune 240.90625.
See [what each host sampled](live-width.md#which-files-draw-did-we-inspect)
before comparing them.

The [known-width follow-up](width-first-draw.md) keeps the measured
path as a control. Separate first draw from two forced draws. Attribute
the difference to the mount contract and layout on that host.

The [reviewed hint](review-frames.md) checks which version reached each
native host after a real write. Its [eight cases](../scripts/explorer/tables/review-frames.csv)
include two denials, with no associated reload. The [verification rerun](../scripts/explorer/raw/live/review-frames-repeat.log)
preserves all eight host records separately, including geometry. The
[scripted Files change](../scripts/explorer/raw/live/files-edit-selection.json)
exercised the selection declarations through apply and undo.

The [Files authoring controls](authoring-trials.md)
time a predefined change. Each of the 32 pairs in [the recording](../scripts/explorer/raw/authoring/files-size-v1.json)
contains both programs. The `files-controls` rows compare reload and the sum
of seven width sends. Subtract ordinary from declarative within each pair.

The separate [independent pair](files-attempts.md) submitted two different
programs. The [native follow-up](files-native-review.md) records 108
observations across eight apply and undo cycles. Use the two runs per
host as traces. Their endpoints differ and the author sample is one per
arm. The archive preserves these records outside the distribution table.

The [second author pair](inbox-attempts.md) edited one shared program.
Their [native traces](inbox-native-review.md) include each host's first
and settled frames. Both panes retained their own selection. Undo showed
the newer input. Rune's animated element bounds temporarily excluded
some glyph centers that the actual clips still included. Keep these
[GPUI](../scripts/explorer/raw/live/inbox-native-gpui-v1.log) and
[Rune](../scripts/explorer/raw/live/inbox-native-rune-v1.log) traces
separate from screen captures.

[Shared component discovery](component-discovery.md) adds 160 release
batches of 32 lookups. Chart `component-discovery` by total mods and
number of consumers. Each point in the distribution is a batch average.
The combined [GPUI](../scripts/explorer/raw/live/scope-gpui-v1.log) and
[Rune](../scripts/explorer/raw/live/scope-rune-v1.log) logs preserve
Inbox apply and undo with discovery and the Files resize and reload
checks. Keep these correctness runs separate from timing campaigns.

### 6. Did the first draw reflect the requested width?

Two combined test runs repeated Files and Inbox review on each native
host. Keep the [first GPUI](../scripts/explorer/raw/live/joined-integrated-gpui-v1.log)
and [first Rune](../scripts/explorer/raw/live/joined-integrated-rune-v1.log)
logs as development observations. The final
[GPUI](../scripts/explorer/raw/live/joined-final-gpui-v1.log) and
[Rune](../scripts/explorer/raw/live/joined-final-rune-v1.log) logs also
record icon positions. All four retain the native test output for review
timings, row revisions and bounds. These were debug runs on a shared
machine. Do not pool them with the focused trials.

Read the two `files-frame` sequences in each final log in order. The
first uses the declared width and the second uses measurement. Starting
at 241 points, the sequence requests 239, 240, 241, 239 and 241.
Across both hosts the declared path matched the requested threshold
on **10 of 10** first draws. The measured path matched on **2 of 10**,
the two 240 to 241 transitions that stayed above the threshold.
Both paths matched on all settled draws. On Rune the first 239 to 240
transition still reported a moving rectangle 239.04688 points wide.
The decision uses the target allocation, while the rectangle reports
the current animation. These observations concern the requested width.

The [layout decision study](width-band.md) passes the visibility
decision instead of every pixel of width. Chart `width-band` by
interval. The 1,200 [raw samples](../scripts/explorer/raw/live/width-band-samples.csv)
include first draw, two draws and views run. At 240 ↔ 241 the new
boolean avoids one view per resize. On crossings both views run.

### 7. What did public commands cost?

The [command palette](framework-progress.md#command-palette-results) exposed a
keyboard discrepancy in the Rune adapter. The two native tests per host
check behavior. Keep them separate from these headless debug measurements.

* [Projection](seven-1.md) compares on-demand hierarchy with catalog lookup
  for 16, 128 and 512 built rows. The [raw pairs](../scripts/explorer/raw/live/seven-1-projection.txt)
  include both costs.
* [Explanation](seven-3.md) separates the row query from normal updates.
  The [filter study](seven-6.md) measured a median increase of 54 µs for
  “toggle” and 40 µs for clearing it. The machine was shared with builds.
* [Replay](seven-4.md) tests equivalence after process exit. The
  [maintenance study](seven-7.md#independent-submissions) records both
  initial submissions separately from the alternating reload controls.

### 8. Which command did the user pick?

The [combined study](framework-progress.md#from-a-click-to-a-reviewed-change)
uses real inspector hit testing, plus separate tests of the same two
authored source changes on both backends.

* The [protocol recording](../scripts/explorer/raw/live/pick-protocol.jsonl)
  has a row per request and reply. Group by host, case and method. Within a
  case check every revision against the original ready status before
  comparing results across hosts without revision strings. The two
  mechanisms for detecting unwanted redraws differ. GPUI counts inspector
  frames. Rune checks the wake callback result and commit count.
* [Source evidence](pick-3.md) includes [raw query costs](../scripts/explorer/raw/live/pick-3-rows.csv).
  These measure core explanation work separately from transport and layout.
* [GPUI](pick-2.md) recorded [watcher stages and paint observations](../scripts/explorer/raw/live/pick-2-gpui.txt).
  [Rune](pick-6.md) recorded [animated geometry and glyph centers](../scripts/explorer/raw/live/pick-6-rune.csv).
  Both tests checked first and settled content, keyboard focus and parent
  receipts. Only GPUI recorded wall-clock stages. A Rune commit count
  cannot be compared with a GPUI paint timestamp. Neither test observed
  physical display presentation.

Run from the checkout root. Preserve stderr as well as stdout. Each
`pick-record ` prefix precedes a JSON object, sometimes after the test name.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked -p moonframe --lib --no-default-features \
  --features markdown,alacritty,docs,messaging,studio command_palette:: -- --test-threads=1 --nocapture
cargo test --locked -p moonframe-rune --lib command_palette:: -- --test-threads=1 --nocapture
```

### 9. What does inspection add while typing?

The [integrated session](framework-progress.md#one-session-from-a-click-through-undo)
connects a pointer hit, a scoped proposal, private host approval and fresh
undo. The [protocol](../scripts/explorer/raw/live/journey-protocol.jsonl)
contains ten requests and replies per host. The [GPUI accessibility result](journey-2.md)
and [Rune first-frame pick](journey-6.md) measure separate host behaviors.

For the [typing experiment](journey-7.md), plot each renderer separately.
Use the `palette-inspection` rows in comparisons.csv. Each condition has
240 measured keystrokes in 12 windows after excluding two warmup pairs.
Times below are median / nearest-rank p95 in ms. The paired column uses
the median of individual differences matched by pair, cycle and key.

| Debug timing boundary | Off | Picking | Paired change |
| --- | ---: | ---: | ---: |
| [GPUI to paint callback](../scripts/explorer/raw/live/journey-7-gpui.csv) | 1.633 / 5.301 | 1.860 / 5.335 | +0.180 |
| [Rune to frame return](../scripts/explorer/raw/live/journey-7-rune.csv) | 1.752 / 2.300 | 1.895 / 2.317 | +0.108 |

Both modes ran zero Luau views during the no-input periods. GPUI still
painted twice per simulated second. Rune committed once in the [first
second](../scripts/explorer/raw/live/journey-7-tail.csv) and zero times in
the second. The two clocks stop at different stages, before presentation.
Neither benchmark sends requests while typing. Keep the pilots separate.

### 10. What happens when a provider stalls?

[Method and controls](desktop-responsiveness.md) · [Full statistics](../scripts/explorer/desktop/summary.csv) · [Release traces](../scripts/explorer/raw/desktop/)

Use the `desktop-provider` rows. With inspection traffic and an outstanding
provider request, the following are guest compositor times in ms, median /
nearest-rank p95. Each cell contains 32 warm clicks in four launches.

| Host | First change | Within 20 RGB levels through the last sample |
| --- | ---: | ---: |
| GPUI | 41.121 / 53.058 | 41.121 / 53.058 |
| Rune | 31.923 / 43.125 | 352.991 / 373.945 |

All 16 blocked launches responded before release and acknowledged the
eventual completion. Of 432 query/explain pairs, five returned stale.
The `traffic_*` rows subtract quiet from active and `stall_*` subtract
done from blocked for the same host, block and click. Keep first clicks
and six fresh-process minimal launches per host separate. The `complete`
metric counts captured samples during idle. App frame counts and physical
scanout remain unknown. Raw CPU deltas have unspecified units and stay
outside the chart table.

The [second-window study](desktop-peer.md) puts the provider in a peer
window in the same process. Use `desktop-peer` rows and the
[48 individual clicks](../scripts/explorer/tables/desktop-peer.csv).
Keep this separate from the single-window campaign. Drop the first click
per launch and pair blocked and done by block, host and click index.
Median first change during a stall was 56.838 ms for GPUI and 31.7085 ms
for Rune. The GPUI control includes a 390.110 ms outlier. Two launches
per condition cannot establish a reliable tail or a speedup.

The [reveal check](desktop-reveal.md) used a fresh four-launch block
and 24 clicks. Both hosts showed completion when the observer raised
the covered window. The observer took its first sample over 250 ms
after confirming window order. Keep those observations separate from
the latency distributions.

### 11. What can a client verify after an edit?

The [outcome records](review-outcomes.md) distinguish writing the file,
loading the expected revision and host observation of a draw. The original
ten-step recording above stopped at queueing. Keep these new traces separate.
For a changed peer during review, the [GPUI](../scripts/explorer/raw/live/inbox-peer-gpui-v1.txt)
and [Rune](../scripts/explorer/raw/live/inbox-peer-rune-v1.txt) recordings
pair each rejection with fresh review and watcher results. They use the
debug fixtures and host-specific timing boundaries from the [Inbox study](inbox-native-review.md).

For [tabs](tab-actions.md), `private-tabs` measures 32 alternating pairs
of ordinary private redraws. The [two independent submissions](framework-progress.md#independent-tab-submissions)
measure a different question about maintaining an explicitly public action.
Both authors added 84 bytes. Do not infer a speed advantage from one pair.

The [Rune shortcut benchmark](tab-actions.md#rune-key-routing-and-repaint-cost)
uses `stack-keys` rows. The paired median cost of handling a key through
a simulated frame rose by 1.85 µs and forced tab repaint by 4.69 µs.
These debug measurements compare two working routes on Rune. They do
not compare renderers or include display presentation.

### 12. Where does launch time go?

The [native study](native-acceptance.md) uses six release launches per
build, alternating all six orders in one Mac guest. In `native-launch`,
`total` measures launch request to the first observed marker and
`to_build` stops at the first element build. GPUI medians were 430.36
and 320.94 ms, Rune 532.76 and 459.01 ms, and Rune with the accessibility
fix 521.78 and 463.31 ms. Six observations make nearest-rank p95 equal to
the maximum. The fixture contains no button. These figures cannot measure
the cost of the disabled button fix. The same study retains accessibility
activation, press receipts, composition and wait controls separately.

### 13. What did better explanations buy?

[Guard inputs](explain-inputs.md) retain both the first implementation
(`guard-pilot`) and the revised lookup (`guard-cost`). For a draw of 24
opted-in controls the paired median added cost was 264 µs in the pilot
and 61 µs in the follow-up. Concurrent builds slowed the pilot baseline.
The difference cannot isolate the lookup change.
The [six Luau pairs](owner-trials.md) expose the benefit of a declared
reason even without access to private state. The `owner-reload` rows
record debug workspace reloads. Both studies exercise shared code.
Keep these separate from renderer timings. The [new client](owner-trials.md#could-a-new-client-undo-the-change)
also left its failed first undo and successful retry in the archive.
The [job card journeys](authorized-edits.md) show what each host observed.

### 14. How can a client identify the change it just made?

The [provider trial](site-intent.md) binds public intent to one revision.
The [fresh client](intent-client.md) used six requests to obtain and check
the load on each mapping, stopped after one without a mapping, and stopped
after five when a newer revision intervened. Its [recording](../scripts/explorer/raw/authoring/intent-v1.json)
is functional evidence from a local test host. These request counts do
not measure latency. The [Rune guard trial](guard-visibility.md) addresses
a separate question about which part of a named control could be hit.

### 15. Which startup work can a window skip?

The [instrumented follow-up](startup-phases.md) has a different baseline
from study 12. Use `startup-launch` for six blocks of three hosts or
configurations and `startup-input` for the separate click runs. The
`defer-minus-rune` rows pair measurements within each block using two
modes of one release binary. Deferring unopened gallery demos improved
the first marker in all six blocks. Median paired saving was 268.01 ms.
The first click reached Luau in every configuration. The median paired
change from click to the green threshold was +7.67 ms, with both signs
represented. See the [distributions](../scripts/explorer/startup-phases/summary.csv)
for the ordering of build, submission and the sampled display result.
Keep the pilot and high-load series out of those comparisons.

### 16. Which catalogue work is worth parallelizing?

The [catalogue study](catalogue-cost.md) times the shared workspace in
fresh release processes. Use `catalogue-phases` for the serial breakdown.
Keep the worker-count sweep and initial cache transfer experiment separate
from `catalogue-matched` and `catalogue-repeat`. Catalogue construction
was faster in all 48 pairs. The two 24-pair series saved a median 184.07
and 118.59 ms respectively. Opening the gallery after a reload cost an
extra 8.41 and 4.92 ms in the median pair. Show both outcomes. The guest
launch measurements above used different builds.

### 17. How long does the first click take?

The [timeline](../scripts/explorer/first-click/timeline.svg) shows every
trial from [ten immediate blocks](first-click.md). In `first-click-now`,
use `first` for response and `threshold` for the old color test. Only
`instant-minus-control` isolates the effect of the color spring on the
same Rune executable. Its paired medians were −1.37 ms and −204.48 ms,
respectively. Keep `first-click-later` separate. It delayed the first click
by one second. The [Luau opt-out](instant-feedback.md) tests an individual
element in fixed animation steps, separate from the guest control.

### 18. Which part of a button can a person click?

The [GPUI](guard-visibility-gpui.md) and [Rune](guard-visibility.md)
draws use the same [Luau fixture](../crates/moonframe-core/fixtures/guard-visibility.luau).
The original GPUI capture measured a 101-point button at 1×. Both
renderers now allocate 160 points. Only 82 points survive clipping.
Use the recorded guard revisions to distinguish the two states of the
control. The duplicate button label alone cannot identify it.

### 19. What improved between launch and the first click?

Use [launch and memory](launch-memory.md) for eight blocks of five
guest launches. The `launch-memory` rows separate the marker, dispatch,
first change and settled color. Compare Rune's serial modes to isolate
demo deferral. Kernel peak RSS covers the process through settling.
Sampled launch RSS ends at the marker. Both are in bytes.

### 20. How long is the window busy during a reload?

The [watcher sequence and runs](catalogue-watch.md) separate preparation,
apply and total time. Keep the busy release pass separate from the four
back-to-back repeats. Plot each `catalogue-watch-*` study in its own
panel. Use paired changes for the worker effect within each pass.

### 21. Can an outside client verify its edit and undo?

[Tally](live-review.md) preserves the public exchanges and checks the
query in both Luau and the search control. [Trial timings](../scripts/explorer/tables/live-review.csv)
feed the `live-review` distributions. Use each host's own test-window
boundary. Separately, [macOS observations](os-guard.md) compare AX
queries with delivered actions and Japanese input receipts. Retain the
single observations as traces, including the stopped Rune launch.

### 22. Does waiting after launch help the first click?

The [64-launch follow-up](startup-dispatch.md) keeps the four release
configurations separate. The [figure](../scripts/explorer/figures/dispatch.svg)
shows each process in block order with the split at shell dispatch.
The bars begin at click posting, after any added wait. Read the
`startup-dispatch` rows with the [two raw blocks](../scripts/explorer/raw/startup-dispatch/)
and the timing limits in the report. The medians printed beside the
bars describe each group. For the effect of the wait, use the paired
`later-minus-now` rows. For Rune parallel with deferred demos, the
median paired time to first change increased by only 0.9 ms.

### 23. Where does reload verification spend time?

[Catalogue verification](catalogue-recheck.md) times watcher registration
and separates the source scan from installing previews and reloading
modules. The two `catalogue-recheck-*` series cover different periods of
machine load. Compare the same binaries inside each series. The 64
observations per build come from four processes.

### 24. What survives a reviewed edit to an existing control?

The [Cairn study](mounted-review.md) used the shipped palette in two
isolated test windows. The [numbered transcripts](../scripts/explorer/raw/mounted-review/)
produced [18 observations](../scripts/explorer/tables/mounted-review.csv).
The `mounted-review` rows give cumulative microseconds to preview, disk
decision and draw check. Every apply and undo needed a scripted reopening.
Keep the missing-response checks and both failed permission pilots out
of the timing comparison. These runs measure debug test harnesses.

### 25. Which bounds control an accessibility hit?

[GPUI and Rune](native-boundaries.md) supplied real trees to their pinned
AccessKit consumers in two configurations. The [Rune diagram](../scripts/explorer/figures/clip.svg)
also includes the unsuccessful button-only attempt. The [logs](../scripts/explorer/raw/native-boundaries/)
preserve both geometry and Japanese composition events. These are
correctness checks. The [earlier macOS observations](os-guard.md)
used the original builds. Section 28 repeats the OS probes with both candidates.

### 26. Did the app receive the click?

The [instrumented guest](event-delivery.md) observed the application
and window entry and return for mouse-down and mouse-up. Read the
[24 instrumented clicks](../scripts/explorer/figures/delivery.svg)
with their [uninstrumented controls](../scripts/explorer/event-delivery/summary.csv).
The `event-delivery` rows include signed deltas within blocks and signed
times from mouse-up return to shell dispatch. One early timestamp failed
the ordering check. Keep the failed block and the full rerun together.
The largest waits on this heavily loaded host occurred in different
intervals for the two renderers.

### 27. What remains on the host during a preview?

The [Cairn worker comparison](worker-review.md) pairs synchronous and
worker replay in each debug binary. [Individual clocks](../scripts/explorer/tables/worker-review.csv)
retain the run order, stale-input trial and capture, replay and approval
times. The `worker-review` rows pair only the elapsed time through the
draw check. Host preparation covers less work than synchronous preview.
Keep the worker interval alongside it. The [typed-query captures](palette-lifecycle.md)
use a separate headless Rune script and a manual reload.

### 28. Did the clip reach macOS?

The [guest validation](native-validation.md) checks what macOS reported
at four offsets on each host with and without the candidate patches.
The [frame and hit diagram](../scripts/explorer/figures/ax.svg) uses
the original button and its descendants. Both patched frames measured
82 points. Only the two inner probes found the button. The
[records](../scripts/explorer/raw/native-validation/) also include
Return during Japanese composition, the subsequent submission and
failed conversions. Keep build profiles and failed controls visible.
These observations support correctness claims for this fixture only.

### 29. Which frame did the capture callback deliver?

The [quiet guest campaign](frame-delivery.md) kept the same release
executables. It linked the first change to [one buffer per process](../scripts/explorer/frame-delivery/buffers.csv).
The [two clocks](../scripts/explorer/figures/frame.svg) differ even with
the same pixels. Keep the signed gap, the [host load samples](../scripts/explorer/raw/frame-delivery/quiet-load.jsonl)
and both hook conditions. The change in load across studies prevents
attributing the shorter waits to a code change.

### 30. Can the app keep taking input while someone reviews an edit?

See the [interactive controller](interactive-review.md) and
[guest keyboard sequence](desktop-review.md). The
[test-window CSV](../scripts/explorer/tables/interactive-review.csv)
retains every response, including rejected decisions. The summary
groups only ready and written receipts. Keep the separate
[guest clocks](../scripts/explorer/desktop-review/commands.csv)
and [window captures](../scripts/explorer/figures/desktop-review/)
with the launches that produced them. An operator can try both
examples locally. The archived decisions are scripted.

### 31. Can an accessibility action reach the wrong button?

The [geometry study](native-geometry.md) distinguishes a GPUI action
sent by node ID from a pointer click, then compares Rune containment
with consumer hits. The [diagram](../scripts/explorer/figures/geometry.svg)
comes from [two raw test logs](../scripts/explorer/raw/native-geometry/).
These are fixed cases, including repeated samples after scrolling back.
The revised patches still need native tests.

### 32. Which Metal submission produced the first changed pixels?

The [tagged frame study](frame-submit.md) pairs six tagged launches per
renderer with six controls each. Each [timeline bar](../scripts/explorer/figures/submit.svg)
ends at the first changed buffer callback. A separate mark shows the
corresponding control. The probe changes rendering work. Use the
[raw records](../scripts/explorer/raw/frame-submit/) to distinguish the
Metal commit call from its return, completion and the observer's callback.

| Tagged median in ms | GPUI | Rune |
| --- | ---: | ---: |
| AppKit mouse-down to shell dispatch | 0.361 | 14.257 |
| Shell dispatch to commit | 0.732 | 0.371 |
| Commit to capture callback | 18.706 | 13.243 |

Each row takes a median of individual intervals. They need not add up
to the median click. Physical display latency is still unknown.

### 33. What does it cost to review a second app?

In [the shared review experiment](second-review.md), the same debug
test executable per host exercised both apps in alternating order.
Each cell below has four journeys and 16 successful previews. The
[per-preview table](../scripts/explorer/tables/second-review.csv) keeps
nanoseconds for host preparation and worker replay, microseconds for
the entire command response. Approval, disk writes and redraw follow.

| Median in µs | Host capture | Worker replay | Ready reply |
| --- | ---: | ---: | ---: |
| GPUI Cairn | 416.8 | 3230.7 | 3903.0 |
| Rune Cairn | 390.4 | 2987.5 | 3552.0 |
| GPUI Inbox | 494.3 | 3751.6 | 4486.5 |
| Rune Inbox | 468.2 | 3544.6 | 4194.5 |

See the [desktop check](inbox-desktop.md) for a separate test of which
pixels changed at apply and undo. Those command times include real
window scheduling and use a different build from the library tests.

### 34. Can VoiceOver still activate a clipped row?

On both patched builds [VoiceOver](native-voice.md) activated the
intended visible targets. After a scroll the same point hit Third.
With the cursor still on First, Rune delivered First and GPUI produced
no receipt. Routing the cursor back to the pointer delivered Third on
both. Use the [receipts](../scripts/explorer/raw/native-voice/summary.json)
and the separate AXPress controls. These were single scripted sequences,
with no frequency estimate or recorded speech.

### 35. Does the first click wait for the display link?

The [input experiment](input-route.md) retained 24 diagnostic launches
and six matched blocks of six fresh processes. Median time from the
AppKit mouse-up return to shell dispatch was −0.404 ms on GPUI and
+9.389 ms on Rune with the additional trace. The negative value means
dispatch happened inside the call. The simpler controls gave −0.477 ms
and +3.911 ms. In five of six interventions Rune dispatched before the
withheld tick. The other block is worth repeating. Under variable load,
these data do not justify disabling display pacing.

[Every block](../scripts/explorer/figures/route.svg) ·
[Raw records](../scripts/explorer/raw/input-route/) ·
[Event boundaries](../scripts/explorer/input-route/routes.csv)

### 36. What happens to a hidden accessibility target?

The [activation follow-up](visible-press.md) kept the cursor on First
and scrolled until a point query found Third. A press previously activated
the hidden First on Rune. The candidate revealed First without activating
it. A second press activated First. GPUI left Third under the point and
delivered neither press. Both activated Third after routing to the pointer.
The [recordings](../scripts/explorer/raw/visible-press/) include unsuccessful
VoiceOver setup attempts. These are scripted macOS observations. The
[GPUI](../scripts/explorer/visible-press/gpui.patch) and
[Rune](../scripts/explorer/visible-press/rune.patch) changes are candidates
on top of the geometry work. Neither dependency pin changed.

### 37. How much did one Luau style change?

[Eight matched blocks](motion-route.md) used the same executable per
renderer with the default style and with `transition = "none"` on just
the changed class. Rune went from 431.86 ms between the first changed
capture callback and exact green to zero. GPUI needed zero extra samples
in both conditions. Use the [per-process timings](../scripts/explorer/motion-route/trials.csv)
and [callback figure](../scripts/explorer/figures/motion.svg) to separate
animation from input delivery.

### 38. Where does the review spend window time?

The [debug study](review-scale.md) collected 144 previews with one or four
consumers. The [broad comparison](../scripts/explorer/figures/scale.svg)
spans varying load. In a separate [alternating repeat](../scripts/explorer/figures/repeat.svg)
each renderer used its original and modified executables in ABBA order
with four lists of 96 rows. Two processes per build made three previews each.

| Median ms | Prepare | Total capture | Complete | Ready reply |
| --- | ---: | ---: | ---: | ---: |
| GPUI original | 3.48 | 21.46 | 2.31 | 178.10 |
| GPUI shared tree | 1.24 | 20.52 | 1.24 | 187.79 |
| Rune original | 5.01 | 28.56 | 2.31 | 234.64 |
| Rune shared tree | 1.29 | 21.32 | 1.21 | 187.90 |

Prepare is part of capture. Worker replay separates capture and completion.
The reply includes scheduling and replay. It got slower on GPUI despite
the window savings. [All 24 captures](../scripts/explorer/raw/review-scale/repeat/samples.csv)
exceeded 8.33 ms. Keep debug timings separate from display measurements.

### 39. Does the guard cost more than the copy?

In [12 passes per tree](capture-budget.md), the dense 96-row guard
took 5.762 ms with full formatting and 1.363 ms with fixed field counts.
The first copy took 0.771 ms. In [24 debug previews](../scripts/explorer/raw/capture-budget/samples.csv)
with four lists each, median capture fell from 23.41 to 9.22 ms on GPUI
and from 27.18 to 9.73 ms on Rune. The [plot](../scripts/explorer/figures/budget.svg)
separates repeated core measurements from two launches per build per host.

### 40. When does the display link matter?

[Eight guest blocks](input-pacing.md) paired early and delayed clicks
across four conditions. The [32 trace and skip launches on Rune](../scripts/explorer/figures/pacing.svg)
split by the age of the previous submission. All seven recent sends
followed a forwarded tick by 0.45–0.82 ms. The other 25 preceded it.
The [per-click data](../scripts/explorer/input-pacing/routes.csv) also
retain the GPUI control, declined starts and four separate pilots.
Host load varied. One run ended before exact green, so its early events
remain paired while exact-color comparisons involving it use seven blocks.

### 41. Can a link still activate a neighbor?

[GPUI handler tests](listener-press.md) exercised explicit callbacks and
pointer fallback on the same twelve cases. Stock passed one, the button
guard passed five, and the [candidate](../scripts/explorer/listener-press/gpui.patch)
passed all twelve. These headless checks cover current layout, including
missing, clipped and disabled targets. Custom geometry and real VoiceOver
navigation need separate validation before adoption.

### 42. Can adjacent Luau rows move independently?

[Six permutations per host](sibling-motion.md) put three policies in
the same buffer. All 12 instant rows were green at first change.
The [sample plot](../scripts/explorer/figures/siblings.svg) shows the
default matching instant on GPUI and matching the fade on Rune. In one
Rune launch all three rows were green before the first changed sample
could distinguish the policies. Keep that launch in the denominator.

### 43. What did earlier dispatch buy?

In [36 balanced guest launches](input-restart.md), a pixel tag connected
each mouse-up to the actual Metal command buffer and the first changed
capture. The [timeline](../scripts/explorer/figures/restart.svg) shows
all six conditions and every launch. Four separate pilots stay in the
[recordings](../scripts/explorer/raw/input-restart/). The guest had a
nominal 16.67 ms display period. The host was busy for 60% and 64% of
the two main batches even with the other study builds paused.

| Paired median difference, conditional minus trace | All short pairs | Both eligible |
| --- | ---: | ---: |
| Pairs | 6 | 5 |
| Mouse-up return to dispatch | −22.37 ms | −23.21 ms |
| Mouse-up return to changed callback | −16.45 ms | −17.35 ms |
| Mouse-down post to changed callback | −5.36 ms | −7.87 ms |

Use [the full schedule](../scripts/explorer/input-restart/summary.csv)
for the assigned conditions and [matched states](../scripts/explorer/input-restart/matched.csv)
to examine the mechanism. Each of the five forced fallbacks put two
commits within a nominal refresh period. Keep this as diagnostic evidence.
No usable physical presentation timestamps were available for those pairs.

### 44. What did the button and listener checks miss?

The [GPUI matrix](../scripts/explorer/figures/controls.svg) uses the same
20 cases for all four implementations. The old listener guard passed all
12 original cases, then failed every new one. The [standalone candidate](../scripts/explorer/custom-press/gpui.patch)
preserves layout for custom hooks, checks the final target and prevents
synthetic children from falling back to a pointer click. It passed all
20 cases. [Test details and limits](custom-press.md) cover late changes
to ancestors, unsupported transforms and the separate OS validation needed.

### 45. How much of the preview wait is still on the window?

[Release tests](capture-release.md) used the same 96-row lists and four
consumers as the debug follow-up. One executable per host ran the original
and new check in alternating order. Each process covered stale refusal,
approval and a fresh undo. Each cell below is a median in ms across six
previews. [All 24 captures](../scripts/explorer/figures/release.svg) fit
8.33 ms. These measurements stop before display.

| Release test window | Capture | Worker replay | Ready reply |
| --- | ---: | ---: | ---: |
| GPUI original | 5.36 | 46.16 | 52.27 |
| GPUI new | 2.17 | 42.33 | 45.38 |
| Rune original | 4.70 | 39.97 | 45.31 |
| Rune new | 2.29 | 39.58 | 42.42 |

For each [optimized preview](../scripts/explorer/raw/capture-release/samples.csv),
divide replay time by total reply time before taking a median. That
gives 93.5% on GPUI and 93.4% on Rune. The hosts ran sequentially on a
shared machine after heavy builds. Compare the checks within each host.
The experiment cannot rank renderers or establish a frame rate.

### 46. Can two threads replay the same review safely?

The [shared worker experiment](replay-stages.md) kept both independent
Luau draws and the ordered checks for each of four consumers. Each
release process covered stale rejection, approval and fresh undo.
Across four processes per mode, the median [preview reply](../scripts/explorer/figures/worker.svg)
fell from 34.16 to 21.62 ms. The serial worker spent a median 15.20 ms
on original draws, 15.28 ms on proposed draws and 1.08 ms on review
checks including dropping originals. Parallel draws overlap. Use the
[worker clock](../scripts/explorer/raw/replay-stages/samples.csv) to
compare waits, 31.92 versus 19.44 ms.

The [process records](../scripts/explorer/raw/replay-stages/processes.csv)
show median maximum RSS of 60.18 and 60.71 MiB. The separate macOS
peak footprint rose from 46.95 to 49.31 MiB. A single consumer always
ran serially, even in the helper arm. Keep that [control](../scripts/explorer/raw/replay-stages/controls.csv)
separate. This measures one shared implementation without renderer or
display work. It cannot establish a speedup in either desktop.

### 47. Did the right control handle the press?

In the [guest recordings](../scripts/explorer/raw/overlap-press/guest.jsonl)
macOS returned success for all eight AXPress requests in both builds.
With the earlier GPUI patch, four requests reached the wrong control
or more than one control. The [callback chart](../scripts/explorer/figures/overlap.svg)
shows what changed when the fallback invoked only the target's bound
handler. A blocked center suppressed the click even though an exposed
edge accepted a real pointer. [Reproduction and tradeoffs](overlap-press.md)
cover the separate pointer capture test. VoiceOver remained off.

### 48. Can Rune handle a press before the next tick?

The [runtime patch](input-drain.md) lets an eligible press through when
the display link restarts and returns Wait. It leaves the frame clock
and drawable acquisition on the normal path. [Event order](../scripts/explorer/figures/drain.svg)
shows the narrow case. A release mixed with other actions stays queued.
The [focused runs](../scripts/explorer/raw/input-drain/runs.json) compare
test identities on the pinned runtime and candidate. The earlier 23.21 ms
dispatch change belongs to the forced failure in study 43. This run
provides no latency estimate.

### 49. Does faster table traversal shorten a Luau review?

The [reader experiment](reader-replay.md) visits the same 14,232 tables
per preview across four consumers. In the instrumented runs median scan
time fell from 12.25 to 9.77 ms and total checked read time fell from
30.85 to 28.05 ms. The clocks overlap. In the first separate builds
without inner clocks, [24 previews per build](../scripts/explorer/raw/reader-replay/clean.csv)
took 52.13 and 52.56 ms at the median from command to ready reply.
The [chart](../scripts/explorer/figures/reader.svg) keeps that result
separate from a [second run](../scripts/explorer/raw/reader-replay/pairs.csv)
that pairs process medians for replay alone. With the same two binaries
under lower load, the callback won 20 of 24 pairs with a median reduction
of 4.36%. Median reply time across the repeat previews fell from 34.81
to 33.97 ms. Keep the two load conditions separate.

### 50. Does an accessibility press steal the next keystroke?

A [macOS guest](press-focus.md) pressed a control and typed a character.
With the previous GPUI patch, the plain, parent, nested and covered
targets all took typing away from Draft. Binding the fallback directly
to the requested control kept typing in Draft for all four. Compare the
[focus matrix](../scripts/explorer/figures/focus.svg) with the
[guest events](../scripts/explorer/raw/press-focus/guest.jsonl).
Real clicks and explicit focus requests still worked. Both builds
accepted an explicit focus request on a disabled button. Its press
did nothing. VoiceOver remained off.

### 51. What did early input change in a Rune window?

In [24 guest launches](drain-window.md) the candidate delivered a press
early on all six 12 ms holds and none of the six 55 ms holds. With
short holds, the median within-block difference was 20.91 ms earlier
for dispatch, 3.09 ms later for the tagged commit and 0.98 ms earlier
for the first changed capture callback. See [every pair](../scripts/explorer/figures/window.svg)
and the [individual timings](../scripts/explorer/drain-window/trials.csv).
No measured gap from the previous commit fell under the nominal guest
period. The capture results vary in both directions. The defensible gain
is earlier application work. Physical presentation remains unmeasured.

### 52. Does the Luau reader win carry over to real windows?

[Both hosts](reader-hosts.md) rebuilt the same 1,397-node view on 384
verified clicks in 32 independent launches. The production reader won
four of eight warm pairs on GPUI and five on Rune. The [paired chart](../scripts/explorer/figures/hosts.svg)
shows the spread. On GPUI a 0.97% median paired saving coexists with
slower aggregate medians (3.80 to 4.83 ms). Rune medians were both
about 4.81 ms. No reliable live improvement emerged in these development
hosts with optimized core.

[View and reader clocks](../scripts/explorer/figures/variance.svg) moved
together across launches, including time before the reader ran. This
observation cannot identify the cause. Keep [cold reads and warm draws](../scripts/explorer/raw/reader-hosts/samples.csv)
separate and avoid comparing those numbers to the release worker in study 49.

### 53. Can a background job use Rune’s head start?

[The search trial](drain-async.md) reused the study 51 binaries. For
short holds the worker started 23.56 ms earlier and finished 28.03 ms
earlier at the median across six pairs. Results arrived before frame
admission on all five early deliveries. Median time to the first changed
capture fell by 40.39 ms across pairs. Long holds showed no consistent
gain. The [two hold lengths](../scripts/explorer/figures/async.svg) use
the same scale and the same mouse-up origin. Check the [complete rows](../scripts/explorer/drain-async/trials.csv)
for delivery jitter, search duration, later frame gaps and final color.
The ranking itself took a median 4.03 ms less within short pairs, so the
dispatch change alone cannot explain all observed savings.

### 54. What happens if a button is disabled during a press?

[Three 26-step guest sequences](focus-policy.md) compare two custom
GPUI controls with AppKit. Removing activation handlers and skipping
disabled tab stops prevented four activations that an accessibility
flag alone allowed. Explicit focus and ordinary traversal behaved
differently. Guest keyboard settings also skipped the enabled AppKit
button on Tab. VoiceOver was off.

A separate headless test held Space or the mouse through a rendered
disable and re-enable cycle. Both releases still activated a real
gpui-base button. The [proposed cancellation patch](../scripts/explorer/focus-policy/gpui.patch)
stopped both stale activations and allowed a fresh press. The
[results matrix](../scripts/explorer/figures/policy.svg) separates
the [guest observations](../scripts/explorer/raw/focus-policy/summary.csv)
from the headless regression. No renderer pin changed.

### 55. Isolate the checked Luau reader

In [one release binary](reader-paired.md) both readers traversed the exact
same Luau value. Across 32 processes the new reader saved a median 7.60%
on warm draws. Every process favored it in both orders. The saving was
5.93% when the old reader ran first and 8.55% in reverse. Repeating the
same reader made the second warm read about 1% slower. Cold controls
went the other way. Show [both orders and the controls](../scripts/explorer/figures/paired.svg)
alongside the [raw draws](../scripts/explorer/raw/reader-paired/samples.csv).
This isolates traversal of a 1,397-node view. Study 52 remains the
evidence for live renderer performance.

### 56. Can a search worker use the head start during a burst?

In [six matched pairs of Rune windows](drain-stream.md), each window
received two bursts of eight clicks. All [192 clicks](../scripts/explorer/drain-stream/events.csv)
reached the worker once and in order. The candidate advanced the median
dispatch in all six blocks, by a median 2.59 ms. The worker finished
ranking later in four blocks, by a median 9.77 ms across all six.
The final green capture arrived a median 31.83 ms later from the last
posted release. The queue and the amount of work in flight varied.
Keep [dispatch and completion](../scripts/explorer/figures/stream.svg)
separate. Neither establishes when a physical display changed.

The [position breakdown](../scripts/explorer/figures/burst.svg) explains
why measuring only the first click is risky. The median interval between
dispatch and worker start rose from about 0.48 ms on the first click in
both builds to 72.94 ms on baseline and 101.35 ms on the candidate by
click eight. The candidate also spent longer computing. Repeat with
fixed work per request before attributing this difference to scheduling.

Both builds went quiet in all twelve idle intervals. During activity,
233 of 464 baseline gaps and 226 of 467 candidate gaps between commits
were shorter than the nominal 16.67 ms period. None was shorter than
half a period. These are command buffer timestamps. The display can
present on a different schedule.

### 57. Can a disabled Luau button inherit an old press?

The [real Moonframe button](button-interrupt.md) stayed mounted during
two redraws. With one disabled frame in between, releasing either
the mouse or Space still incremented the Luau counter on stock GPUI
0.3.0. The [patch](../scripts/explorer/focus-policy/gpui.patch) stopped
both activations in the headless tests and the macOS guest. With the
button continuously enabled, release still counted once. Two subsequent
presses worked in every case. Compare [the action counts](../scripts/explorer/figures/interrupt.svg)
with the [individual states](../scripts/explorer/raw/button-interrupt/samples.csv).
VoiceOver was off in the guest. This checks cancellation independently
of focus policy.

### 58. What if only one of the handlers disappears?

The earlier cancellation patch handled a fully disabled button. It still
let an unrelated drag binding keep a pending click alive. In [46 headless
cases](gesture-bindings.md), stock GPUI matched the intended callbacks
in 21 cases and the first patch matched in 25. The [revision](../scripts/explorer/gesture-bindings/gpui.patch)
matched in 46. The [matrix](../scripts/explorer/figures/bindings.svg)
counts exact callback agreement, including which version of the handler
or payload ran. Keep the [observations](../scripts/explorer/raw/gesture-bindings/samples.csv)
beside the proposed policy. Study 57 tested the previous patch in the guest.

### 59. Can another drag overtake an early Rune press?

The [runtime test](drag-order.md) sent a button release and a second
gesture before the next admitted frame. The candidate advanced the
button release in the nine runs without a prior timer and deferred it in
the other nine. Both builds delivered all 48 moves in order, consumed
every scheduled wake once and canceled without a click. These [sequences](../scripts/explorer/raw/drag-order/samples.csv)
exercise gesture ordering under controlled waits. Timing is outside
their scope.

### 60. Can a busy worker use an earlier press?

We replaced variable ranking with [two controlled service targets](drain-control.md).
With an 8 ms target and about 45 ms between posts the paired median
change in completion was −0.09 ms. At 65 ms the candidate finished
5.71 ms earlier. Dispatch advanced just 0.71 ms. The [six paired
blocks](../scripts/explorer/figures/service.svg) put the largest shift
in time waiting for the previous result to publish. Service overshot
both deadlines and posting intervals varied. The measurements cannot
attribute that shift to the early path alone.

The recovered [24 windows](../scripts/explorer/raw/drain-control/main.jsonl)
span 136.35 s on the guest clock. We verified all 384 ordered requests
and responses after a host collection timeout. AppKit saw 777 of 1,440
tagged moves, all in order. Report the [missing tags](../scripts/explorer/drain-control/gestures.csv)
alongside the clicks. We cannot infer continuous delivery from this run.

### 61. Does the faster reader help with a single traversal per live draw?

[Sixteen launches](reader-alternate.md) alternated the checked readers
on a 96-row Luau conversation list in a macOS guest. A draw used just
one reader. Compare the same selection, reverse the order, then give each
launch equal weight. The [chart](../scripts/explorer/figures/alternate.svg)
shows all eight launches per renderer. Negative means earlier.

| Paired median change, ms | GPUI | Rune |
| --- | ---: | ---: |
| Checked traversal | −0.245 | −0.203 |
| Luau view plus traversal | −0.305 | −0.235 |
| Click post to captured marker | −0.713 | +0.559 |

Traversal improved in eight GPUI and seven Rune launches. At the marker,
seven GPUI and two Rune launches improved. Keep the single-pass reader.
The [raw clocks](../scripts/explorer/raw/reader-alternate/samples.csv)
support a local saving. The display result changed direction across
hosts. This experiment cannot establish a common input latency benefit
or rank the two renderers.

### 62. Does the GPUI fix survive a real Luau redraw?

A scratch host kept a drag listener on the same button while Luau
changed its click binding. [All three native builds](binding-window.md)
ran nine gestures each in the macOS guest. Stock and the earlier fix
each delivered four unwanted actions. The revision suppressed all four.
A continuous press across a replacement called the new handler. All 54
subsequent presses worked. [Release results](../scripts/explorer/figures/live_bindings.svg)
come from the [observed state](../scripts/explorer/raw/binding-window/samples.csv)
of the Luau app. The drag listener was specific to the test build.

### 63. What was waiting with the Rune press?

The [instrumented candidate](drain-identity.md) handled all 256 clicks.
Without explicit moves, 45 of 128 presses ran early. With four tagged
moves posted per gap, just seven did. [In the second burst](../scripts/explorer/figures/queued.svg)
17 releases encountered a primary press followed by a hover with a
different input timestamp. One saw a physical key event first. The
[ordered traces](../scripts/explorer/drain-identity/events.csv) show
dispatch attempts. They cannot tell us which items were in the earlier
untyped run.

A [focused Rune regression](../scripts/explorer/raw/hover-order/regression.patch)
exercises both handlers and checks the state the hover receives.
Keep the single-action rule. The measured second action can have its
own effect.

### 64. Where did the time saved in Luau go?

[Stage clocks](reader-display.md) tied each of 432 verified clicks to
one traversal and one sample. On warm draws the production read saved
7.65% on GPUI and 7.54% on Rune, winning seven of eight launches on
each. Yet the paired delay from post to display label increased by
0.726 ms and 0.122 ms respectively. Just 26 of 67 faster GPUI reads
and 34 of 76 faster Rune reads coincided with a shorter delay.
The [clock diagram](../scripts/explorer/figures/clocks.svg) separates
the observer callback from the stream timestamp. On every warm draw
the observer verified the new color before that timestamp.

### 65. Can scheduling the input isolate a display gain?

[Two target offsets](reader-offset.md) kept the same binaries and
changed the guest driver. The [paired clicks](../scripts/explorer/tables/reader-spacing.csv)
show faster median reads in all four host and offset combinations.
The direction of the change in observed latency reversed on each host.
The [plot](../scripts/explorer/figures/offset.svg) shows why the time
between successive markers matters. With that interval fixed, posting
later reduces the measured delay by exactly the same amount.

### 66. Does checking the live binding slow down a dense redraw?

The [GPUI window test](binding-cost.md) changed all 512 cells in each
of 8,640 measured redraws. [Each process pair](../scripts/explorer/figures/dense.svg)
used the same mode order. Balancing opposite orders gave median changes
of −0.46 µs on ordinary draws, −0.89 µs with a held pointer and +0.38 µs
with Space held. Pointer dispatch saved 1.44 µs across both edges.
The reason to take this upstream is avoiding stale actions. A reliable
redraw speedup remains unproven.

### 67. What carries across a burst of Rune input?

The [guest](drain-arrival.md) issued 384 clicks on a fixed schedule.
At 65 ms service, the candidate published the last result 11.36 ms
earlier on average. At 8 ms it was 0.10 ms later. Even the first sends
without early dispatch differed between builds. On the [serial replay](serial-service.md),
roughly 29 ms of delay at the burst ends came from earlier jobs running
over the long target. The [plot](../scripts/explorer/figures/arrivals.svg)
uses the measured arrival times on each build. The replay is an
accounting exercise. It provides no guarantee of a real scheduling gain.

### 68. Did faster Luau reads reach the submitted image?

The [drawable probe](reader-submit.md) joined 432 clicks to the sampled
image by ID. The [paired stages](../scripts/explorer/figures/metal.svg)
show a 281 µs GPUI and 268 µs Rune median saving in the checked read.
Post to commit improved in four of eight GPUI launches and six of eight
Rune launches. The guest returned zero for every linked presentation time.

### 69. What kept drawing after the last click?

[Motion controls](reader-motion.md) isolated a default Rune spring that
survived disabling transitions. After the fix, [four windows](../scripts/explorer/figures/instant.svg)
submitted eight times in total after the final color witness, down from
83. With motion enabled they submitted 80 times, down from 83. GPUI
had zero in each condition. Keep these observations separate from the
headless active-frame count and the reader timing study.

### 70. Which wake could we remove?

[Tracing 648 clicks](rune-wakes.md) identified two identical submissions
after a motion-off click. [Separate builds](notify.md) kept the first
poll and removed the second self-wake for local changes only. Across
[four matched pairs](../scripts/explorer/figures/wakes.svg) submissions
between clicks fell from 189 to 92. The motion-on control rose from
668 to 699. These counts measure work, not perceived speed.

### 71. Can the Mac put a deadline on each image?

[Detached layers](reader-hardware.md) gave a real deadline on each of
12 display-link drawables per run. [Under load](../scripts/explorer/figures/deadlines.svg)
six GPU ends were late. On repeat none were late. All 216 presentation
timestamps across both modes and runs were zero. Keep these controls
separate from the renderer comparisons.

### 72. Did a missing guard mean a missed action?

[Capturing complete stderr](trace-guest.md) exposed six mixed lines in
eight original windows. One split a guard record. Formatting each record
before writing yielded zero mixed lines in eight further windows.
All 256 measured actions arrived in order.

### 73. What did the upstream keyboard tests catch?

The [GPUI suite](binding-suite.md) contradicted one local expectation.
Space and Enter can complete the same press. The [corrected candidate](../scripts/explorer/binding-suite/gpui.patch)
passes the 635 active upstream tests alone and with overlap-press.
Keep the other candidate's guest and cost measurements separate.

### 74. How many submissions disappear over a whole click interval?

In the [repeat](notify-repeat.md) the eight motion-off pairs across two
runs all fell from 72 to 48 commits over 24 complete intervals.
The [matched chart](../scripts/explorer/figures/cadence.png) counts only
the time after the new color was observed. Keep the two measures separate.
Use the same-executable control for interpreting the motion-on counts.

### 75. Did a second Rune window still receive the update?

[Two real windows](notify-peers.md) in one process produced all 72 expected
color updates across four launches. Over eight local sends per version,
the [main window](../scripts/explorer/figures/peers.png) submitted 32 then 24
drawables and the peer submitted 18 both times. Motion was disabled.

### 76. Does the corrected GPUI patch survive a live interruption?

The [live rerun](binding-verified.md) preserved the current callback on
Space down and Return up, unless the binding was interrupted. All 44
fresh clicks across both builds reached their targets. Keep 24 new dense
redraw pairs separate from section 73 and the older candidate.

### 77. Did the two renderers actually submit the same state?

[Markers drawn by Luau](reader-present.md) identified each of 96 states
in eight guest windows. Across [32 warm pairs](../scripts/explorer/figures/present.png)
the median time from read end to the first matching Metal commit was
20.922 ms for GPUI and 5.394 ms for Rune. The comparison table gives
each launch pair one vote instead of pooling states. All 732 drawable
callbacks returned zero for presentation time. Preserve the empty columns.

### 78. Can the client change a layout without opening a conversation?

[Relay journey](relay-integrated.md) · [Measured rows](../scripts/explorer/relay/rows.csv) ·
[Release samples](../scripts/explorer/raw/relay-runtime/cost-border.log) ·
[Idle diagnosis](relay-idle.md)

Both hosts moved the timestamp at 260 pt and kept it inline at 280 and
320 pt. The [figure](../scripts/explorer/figures/relay.png) compares the
boxes after aligning the name. The same geometry survived a blocked
writer and a tracing toggle. All 12 cases preserved the new search and
selection after undo. Only the four narrow cases had a client offer.

The rotating 24-row [release run](relay-runtime.md) recorded 200
publications per condition. Median / p95 in milliseconds was
0.910 / 1.035 originally, 0.912 / 1.027 with the rule enabled and
0.914 / 1.042 when stacked. One inline sample took 10.945 ms.
Other builds ran concurrently. These are shared runtime costs through
the checked view. They cannot rank renderers or establish frame latency.

### 79. Can picking a label change what gets drawn?

[Point hits](visible-integrated.md) · [Studio frames](visible-studio.md) ·
[Native macOS results](visible-native.md) · [Raw pairs](../scripts/explorer/raw/visible-integrated)

An unexpected 76 changed pixels on Rune came from rekeying labels for
inspection. With the original keys, picking left the list unchanged.
On both renderers apply and undo exactly reproduced the earlier pixel
counts at three widths. GPUI drew an extra focused frame in one pilot.
The cause is open. Both full repeats passed the per-second checks.

The [concurrent Studio suites](visible-review.md) each recorded 171
preview replies. Median / p95 in milliseconds was 9.026 / 10.226
in the GPUI build and 9.143 / 10.219 in the Rune build. The
[table](../scripts/explorer/tables/comparisons.csv) also includes the
applied and undone replies and the Relay search and selection timers.
These are debug diagnostics. The suites exercise a shared provider,
and the headless timers include forced settling. Neither ranks renderers.

### 80. Can the inspector leave a draft alone?

[Two renderer journeys](unified-integrated.md) · [Raw clicks](../scripts/explorer/raw/unified-integrated) · [Paired plot](../scripts/explorer/figures/unified.svg)

Both renderers retained newer typing through a reviewed component undo.
A GPUI debug test of ordinary opens found paired median changes of
−195.5 and +61.25 µs on consecutive runs. Keep both and the earlier
pilots. The [concurrent example suites](unified-review.md) recorded
179 preview replies each. Median / p95 in ms was 9.713 / 10.960 for
the GPUI build and 9.924 / 13.591 for Rune. Both use the same provider.
This measures provider work separately from the headless click test.

### 81. What happens to the next keystroke?

[Three linked experiments](transfer-integrated.md) · [Pixels](../scripts/explorer/raw/transfer-integrated) · [Guest traces](../scripts/explorer/raw/transfer-native)

Both hosts checked three Relay sidebars at each scripted review decision.
The independent pixel run confirmed a change at 260 pt and none at 280
or 320 pt. [Replay](transfer-replay.md) connected all twelve original
renderer observations to three fresh Luau processes. In a separate
[Studio guest run](transfer-native.md), Rune required a click to resume
typing. GPUI received the key even though accessibility reported the
window. Keep the composition controls separate from ordinary typing.

## More evidence for the postmortem

| Topic | Studies and controls |
| --- | --- |
| Design, early provider and Finder history | [Original plan and local summaries](semantic-runtime.md#local-measurements), [progress](framework-progress.md), [upstream proposals](../scripts/explorer/upstream/README.md) |
| Two inboxes and stale results | [Replay](two-inbox-replay.md), [stage counters](inbox-stages.md), [attribution](native-inbox-attribution.md), [filter race](revision-replay.md) |
| Luau conversion, allocation and reuse | [View cost](view-cost.md), [reader](reader-measurements.md), [checked rows](checked-measurements.md), [transfer](transfer-measurements.md) |
| Native work and pane visibility | [Frame breakdown](frame-work.md), [panes](pane-measurements.md), [viewport](current-bounds.md), [cache validity](incremental-validity.md) |
| Motion, scrolling and idle | [Joint study](motion-and-scroll.md), [identity](transition-identity.md), [Rune idle](rune-idle.md), [GPUI safety](gpui-safe.md), [width thresholds](live-width-next.md) |
| Live edits and recovery | [Worker handoff](window-worker.md), [large owner](window-large.md), [indexed rows](window-indexed.md), [recovery](window-recovery.md), [reviewed writes](patch-commit.md) |
| Editor measurements | [GPUI](save-gpui.md), [Rune](save-rune.md), [first GPUI reload](reload-gpui.md), [first Rune reload](reload-rune.md) |

## Data dictionary and provenance

Each row of `tables/comparisons.csv` identifies study, scope, host,
condition, metric, unit, center method, sample count, minimum, center,
p95, maximum and the source path relative to the repo root. These are
chart inputs for common questions. The manifest also covers samples,
fixtures, control logs and full reports outside those questions. Some
early measurements, including the Bash comparison, survive as summaries
in the notes only. Never expand a median into imaginary samples.

- `guest` includes scheduling and screen observation. Compare only like
  workloads, endpoints and conditions within a campaign. In the grant
  study, `first` means first **click** to threshold. In the pixel study,
  `warm_first` means first **change** on subsequent clicks.
- `binding-cost` compares launch summaries across 24 pairs and
  separately in each run order. AB ran stock first. The draw p95
  distribution contains process percentiles. Keep the
  [opposite-order check](../scripts/explorer/raw/binding-cost/balanced.csv)
  separate from the medians over individual pairs.
- `drain-arrival` reports six paired window summaries at each service
  duration. `drain-arrival-replay` averages the two burst ends in each
  window using the [reconstructed requests](../scripts/explorer/tables/serial-service.csv).
  Its finish times start at actual posting and stop before publication.
- `drain-identity` pairs movement with the no-move control within
  each block and service duration. The four windows per condition
  are independent runs. Keep the 16 clicks in each window together.
- `reader-display` and `reader-offset` follow the matching rule below.
  The latter additionally reports six pairs per target per launch.
  Changes use production minus prior. The callback difference uses
  verification time minus the stream label, which can be negative.
  The [spacing table](../scripts/explorer/tables/reader-spacing.csv)
  leaves clocks absent from the original run empty.
- `reader-alternate` excludes the cold draw and three settling clicks.
  Pair 24 warm draws within each launch by selection, two positions
  apart. Subtract the click post from the ScreenCaptureKit display
  timestamp on each draw before matching markers. Take the median of
  12 new-minus-previous changes, then the median across launches.
  [Reader tables](../scripts/explorer/raw/reader-alternate/launches.csv)
  report savings with the opposite sign. Keep the 432 click receipts
  distinct from the 384 warm observations.
- `drain-control` pairs windows within service target and block. Each
  [request](../scripts/explorer/drain-control/events.csv) measures the
  wait from dispatch until the preceding publication if still outstanding,
  then the remaining handoff until this job starts. Worker service includes
  deadline overshoot. Measure completion directly from mouse-up return.
  The medians of those components need not sum to the median total.
- `drain-stream` pairs window summaries by block. Each window supplies
  a single median dispatch time and a single median worker finish time
  from native mouse-up return. Use the event file for pooled percentiles.
  The final green callback uses the last posted release as its origin.
  The `position-N` rows match by block, burst and index. Each position has
  12 observations from six windows per arm. The `wait` metric includes
  handoff and queueing between dispatch and worker start. The two bursts
  share a process. The pilot stays separate.
  The button study records discrete transitions
  in its own CSV to keep ordered actions together.
- `reader-paired` uses the median time for each reader within each
  process before subtracting. The chart uses the median of the individual
  draw percentages within each process. Exclude the two settling draws.
  The order splits reuse the same warm processes. AA and BB use separate
  launches and compare positions, second minus first for elapsed time.
- `reader-hosts` gives each launch equal weight. Each phase uses the
  median of the draws from one launch, then compares the launches.
  `view_and_read` sums the two intervals per draw before aggregation.
- `drain-async` uses the same `up_` origin as `drain-window`. The
  `post_` series starts when posting the gesture. `compute` and `cpu`
  measure the search itself. `up_green_callback` includes animation.
- `reader-replay` reports instrumented draws under `profile`.
  The two series without inner clocks use `clean` and `repeat`.
  Three preview rows share a process. Pair the adjacent processes
  for inference and keep load conditions separate.
- `drain-window` matches short and long clicks separately by block.
  Times starting with `up_` begin when the AppKit mouse-up handler
  returns. The commit gap starts at the previous submission.
  Negative paired deltas mean earlier delivery or a shorter gap.
- `replay-stages` uses shared Rust code. Draw metrics sum work across
  consumers per preview. Process time and memory have one value per
  launch. `user` and `sys` come from the rounded time output. The
  `elapsed` measurement spans the entire process including startup.
- `input-restart` keeps every scheduled pair. `input-restart-eligible`
  includes only pairs where both launches attempted to restart a stopped
  display link within 25 ms of the prior commit. The two series overlap.
- `test-window` rows for the review worker use debug harness clocks.
  The synchronous draw check and the completed background draw check
  have a common endpoint. Preparing the job stops earlier. The stale
  case deliberately withholds completion and has no paired delta.
- `release-test-window` identifies the optimized release harness with
  the guard switched at process launch. `capture-release-split` times
  isolated core passes in release and `capture-split` in debug.
- `within-host` identifies different native fixtures or timing boundaries.
  `headless` capture uses the same selected-file workload without display.
  `core` excludes both hosts. Times retain the stated unit, except that
  the comparison table converts the GPUI editor key interval to ns.
  Divide ns by 1,000,000 and µs by 1,000 for ms. Wake counters are counts.
- `minus` names specify the signed order. Pair before summarizing. P95 uses
  nearest rank and equals the maximum with ten observations. Launches
  cluster clicks. Sample counts do not imply independent processes.
- Raw Save tables include the original warmups where available.
  `verified-gpui` measures file verification. `save-*` measures the dirty
  editor. `incremental-*` measures reload. Retain the initial GPUI pairs
  separately from final pairs. The build hashes label the headless
  snapshots plus the separate release guest controls. The worktree
  changed during development. A checkout at the parent commit alone
  cannot recreate those binaries.
- In [live records](../scripts/explorer/raw/live/), `shell-reload-pilot`
  predates shared revisions. `rune-distribution` passed 23/50 times,
  `rune-stress` passed 50/50. Both fixture setup and code changed.
  Harness seconds are rounded test durations, unsuitable for frame timing.
  `windows-complete`, `windows-control-final`, `latency-early` and
  `latency-split` are intermediate joins of existing runs. Count each
  underlying click once. Recovered `latency-legacy` and `explorer-checkout`
  lack complete build provenance and stay outside headline comparisons.

## Rebuild and retain

From the repository root, or an extracted archive with Python 3.11+,
run the following offline checks. The analysis uses the standard library.

```sh
python3 -B scripts/explorer/benchmark_archive.py --replay
python3 -B scripts/explorer/report.py | cmp - plans/interaction-measurements.md
```

The replay command checks the evidence and tables, runs the
[offline study checks](../scripts/explorer/archive_replay.py) and compares
the generated SVGs byte for byte. It leaves the images untouched. The PNG
exports are covered by the evidence hashes. Replay also verifies study
manifests and, in an extracted kit, the root `SHA256SUMS` covering probe
sources, notes and analysis code. No benchmark or UI is launched.

To add a study, use a new filename and record hardware, OS, display scale,
build flags and hashes, workload, cold/warm rule, order, timing boundaries,
failed runs and outliers. Keep identifying paths and real application data
out of the kit. Save reviewed PNG exports in `scripts/explorer/figures/`
and keep each SVG alongside its generator. Both formats are checksummed.
Give revisions new filenames. Update the relevant analysis and run the following commands.

```sh
python3 -B scripts/explorer/benchmark_archive.py --write
python3 -B scripts/explorer/benchmark_archive.py --bundle moonframe-benchmarks.zip
```

The writer rejects missing or changed evidence and previously published
comparison rows. Keep corrected measurements under a new study name. The ZIP
contains the measurement kit, study notes, derived tables and `SHA256SUMS`.
It excludes application binaries and the full source checkout. An extracted
copy supports offline analysis. Rebuilding the apps or following source
links needs the corresponding repository. Review the notes and traces
for publication before sharing the archive externally.
