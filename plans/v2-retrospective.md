# Moonframe v2 retrospective working notes

16 December 2026. Write the final article after v2 ships. Start with a
person pointing at a disabled command and asking "Why can't I use this?"
Follow the answer through the running app, a proposed change, a review
and a fresh undo. Show what the person sees alongside what an unfamiliar
agent can establish from public information.

[Original architecture and seven recommendations](semantic-runtime.md) ·
[Progress and remaining gaps](framework-progress.md) ·
[Study index](renderer-benchmarks.md) ·
[Chart data](../scripts/explorer/tables/comparisons.csv) ·
[Evidence hashes](../scripts/explorer/tables/evidence.sha256)

## The experiment behind the article

The [intent control](framework-progress.md#decision-after-the-live-explorer-trial)
is worth showing before the success story. Put the two Rune requests
side by side. The same 232 pt suggestion appeared even when the person
asked only for an explanation. Then show the separate local command and
the explanation after a declined suggestion. The captures matched exactly,
with zero and one outbound request respectively. GPUI also retained its
rejection, approval and selective undo path. The local archive
`2026-12-17-v2-intent-5c0950f5.zip` includes the working changes over that
commit, raw requests, screenshots, tests and `intent_check.py`. The
client was deterministic. Human review and agent comprehension remain open.

On 17 December, the [live Explorer journey](../examples/live-explorer/README.md)
separated the choice of a layout rule from permission to write it. The
client chose the largest offered minimum that fit the pane. At 232 pt it
showed the missing 12 KB at 239 pt and left the 210 and 280 pt samples
unchanged. Compare the GPUI preview with the Rune undo capture. Window
actions were scripted, and Rune replayed the taps from launch for each
capture. The local archive `2026-12-17-v2-live-explorer-451d5043.zip`
holds the transcripts, captures, inputs and raw debug round trips. These
times include worker scheduling and cannot establish display latency or
rank the renderers. Use the diagram in the example for the review path.

The [palette journey](framework-progress.md#one-session-from-a-click-through-undo)
exercised this path in test windows with scripted host decisions. The
[separate client trial](intent-client.md) tested opaque choices. The
[Tally trial](live-review.md) then repeated refusal, apply and undo on
an adapted Meetings page. Show the preserved search text and explain
why extracting a mounted row was necessary. The [Cairn trial](mounted-review.md)
started with an existing component. The unsaved query survived even
though both renderers closed the palette on each reload. Show those
as two separate outcomes. A person reviewing the change in a shipping
app remains the next proof. The [worker experiment](worker-review.md)
kept the query focused and rejected stale approval after new typing.
Compare [before](../scripts/explorer/figures/palette-closed.png) and
[after](../scripts/explorer/figures/palette-kept.png) with the
[input sequence](palette-lifecycle.md). The user types three letters,
reloads, then types four more. The complete word shows that the second
part of the input reached the same field.

The [interactive example](interactive-review.md) brought decisions out
of the test harness. In the [guest trial](desktop-review.md), a script
sent those commands through the actual terminal protocol. Show
[the wrong shell](../scripts/explorer/figures/desktop-review/gpui1-initial.png)
before [the corrected demo](../scripts/explorer/figures/desktop-review/rune-instructions.png).
The first example passed its startup checks and displayed three missing
modules. Then show the [approved label](../scripts/explorer/figures/desktop-review/rune-applied.png)
and [fresh undo](../scripts/explorer/figures/desktop-review/rune-restored.png).
The final letter landed after undo without another click.

Compare that with [Inbox](second-review.md). A person might select a
conversation to explain what they want. Changing the draft prefix edits
the component used by every conversation. The prompt makes that scope
explicit even though the fixture has only one draft. Use the
[individual previews](../scripts/explorer/tables/second-review.csv) to
explain where the work happens. Host preparation and worker replay are
inside the terminal round trip. Adding all three would count work twice.
For the [desktop sequence](inbox-desktop.md) show the third conversation
selected while the second changes, then the fourth selected during undo.
The best control is the last click. Returning to row three reproduces
the entire pre-edit image on each renderer.

```mermaid
flowchart TD
    A["Pick a control in GPUI or Rune"] --> B["Identify owner, action, instance and revision"]
    B --> C["Explain using permitted inputs"]
    C --> D["Preview the offered edit on loaded consumers"]
    D --> E{"Host approves current proposal?"}
    E -->|No| F["Leave source unchanged"]
    E -->|Yes| G["Check source again and write"]
    G -->|Conflict| F
    G -->|Written| H["Reload and verify the intended action on the new revision"]
    H -->|Verified| I["Observe the draw and check preserved state"]
    H -->|Unverified| J["Report what failed"]
    I -->|Undo via fresh review| A
```

A successful write, a verified load, a host draw and visible pixels are
four separate observations. Label which one each experiment reached.

### What the review worker owns

The [worker trace](../scripts/explorer/tables/worker-review.csv) separates
the cost of preparing the job from replay and the subsequent check.
In the stale test, the driver withholds completion until the input
settles. In five of six trials, replay and input handling overlapped.
In all six the host rejected the stale decision.

```mermaid
sequenceDiagram
    participant H as Host
    participant W as Replay worker
    participant L as Live Luau app
    H->>L: Capture approved inputs and consumer revisions
    H->>W: Send isolated job, retain matching ticket
    par Preview
        W->>W: Compare original and proposed draws
    and Continue interaction
        L->>L: Accept typing and advance revision
    end
    W-->>H: Return checked views bound to ticket
    H->>L: Check every current consumer and revision
    alt Input changed
        H->>H: Reject and require a fresh preview
    else Still current and approved
        H->>H: Check disk bytes and publish through write worker
        L->>L: Reload with live state and verify focus
    end
```

## Figures and evidence to keep

1. **How a 600-point window requested 240,000 points of content.**
   Reconstruct the [viewport failure](interaction-postmortem.md) and
   plot the [two run orders](../scripts/explorer/raw/visible.csv).
   Rune's median fell from 123.80 to 106.16 ms while p95 rose from 125.45
   to 127.80 ms. Keep [Finder](../scripts/explorer/expansion-ms.csv)
   with its original campaign. It displayed different metadata.
2. **First response versus finished animation.** The [timeline](../scripts/explorer/first-click/timeline.svg)
   plots all 50 immediate launches. Keep the [PNG](../scripts/explorer/figures/first-click-2026-12-16.png),
   [generator](../scripts/explorer/first-click/timeline.py) and
   [raw trials](../scripts/explorer/raw/first-click/) together. The
   [same-binary control](first-click.md) advanced the first change by
   1.37 ms and the green threshold by 204.48 ms at the paired median.
   The [per-element fix](instant-feedback.md) was tested separately.
3. **Where startup time went.** Plot the [matched](../scripts/explorer/raw/catalogue-cost/matched.csv)
   and [repeat](../scripts/explorer/raw/catalogue-cost/repeat.csv) pairs
   separately. Show the [discarded-cache experiment](catalogue-cost.md)
   and the gallery regression alongside the faster catalogue. In a
   [separate panel](launch-memory.md), show paired marker savings of
   347 and 546 ms alongside the 67.5 ms increase in Rune click latency.
   Label both baselines. The 266 MiB memory saving came from deferring
   demos in the serial Rune control.
   Follow that result with [every click from the next 64 launches](../scripts/explorer/figures/dispatch.svg).
   Keep the [raster copy](../scripts/explorer/figures/dispatch.png),
   [generator](../scripts/explorer/figures/dispatch.py) and
   [raw blocks](../scripts/explorer/raw/startup-dispatch/) together.
   In this [second campaign](startup-dispatch.md) the immediate Rune
   change versus eager serial was +17.2 ms. Adding a one-second wait
   helped only four of eight pairs in the combined build. Show the
   1,175 ms delayed click in full. The app settled its Luau update
   within 1.57 ms on every trial.
   Use [the next study](event-delivery.md) to explain why the dispatch
   boundary mattered. The [stage plot](../scripts/explorer/figures/delivery.svg),
   [PNG](../scripts/explorer/figures/delivery.png) and
   [generator](../scripts/explorer/figures/delivery.py) separate time
   before AppKit mouse-down from dispatch and the first visible change.
   Keep the load caveat and rejected timestamp visible. A later trial
   cannot explain the earlier outlier by itself.
   In the [quiet repeat](frame-delivery.md), compare both clocks from
   [each changed buffer](../scripts/explorer/figures/frame.svg) with
   the [PNG](../scripts/explorer/figures/frame.png) and [generator](../scripts/explorer/figures/frame.py).
   The same guest frame reached the observer before its own display
   timestamp. Do not subtract a constant from historical data to compensate.
   Then follow a [tagged drawable](frame-submit.md) through the first
   changed patch. The [timeline](../scripts/explorer/figures/submit.svg),
   [PNG](../scripts/explorer/figures/submit.png) and
   [generator](../scripts/explorer/figures/submit.py) pair each tagged
   run with an independent control. The orange sliver is real. Each shell
   dispatch was within 0.790 ms of commit. Keep the experiment's probe
   overhead and missing Metal presentation times visible.
4. **Which control survived a reorder?** Use the [pinned](../scripts/explorer/figures/tabs-pinned.png)
   and [reordered](../scripts/explorer/figures/tabs-reordered.png) Rune
   shots with the [tap sequence](../scripts/explorer/figures/tabs-events.json).
   These [headless captures](tab-actions.md) predate the keyboard fix.
   Compare the [GPUI](guard-visibility-gpui.md) and [Rune](guard-visibility.md)
   clip records with the [Rune diagram](../scripts/explorer/figures/clip.svg),
   [PNG](../scripts/explorer/figures/clip.png) and [generator](../scripts/explorer/figures/clip.py).
   The label reached 116 points, so clipping just the button still left
   a hit at 83. The [paired tests](native-boundaries.md) exercise AccessKit
   directly. Mark the two earlier [macOS probe](os-guard.md) offsets.
   Accessibility reported a hit at both while only the inner enabled
   pointer click reached Luau. Then show the [macOS follow-up](native-validation.md)
   with the [four probe offsets](../scripts/explorer/figures/ax.svg),
   [PNG](../scripts/explorer/figures/ax.png) and [generator](../scripts/explorer/figures/ax.py).
   Both candidate patches moved the accessible edge to 82 points.
   The role at 83 changed from a button or its text to a group. Preserve
   the sampled colors and action counts to show what stayed the same.
   Tell the Japanese input story with marked ranges alongside each key.
   The input source alone cannot establish whether text was composing.
   Two original paced trials typed Roman letters and never converted.
   Then ask what happens after an accessibility tool activates the button.
   The [scrolling experiment](native-geometry.md) uncovered a click
   on its neighbor. The [geometry plot](../scripts/explorer/figures/geometry.svg),
   [PNG](../scripts/explorer/figures/geometry.png) and [generator](../scripts/explorer/figures/geometry.py)
   also separate Rune's viewport clipping from its transform handling.
   Close with [VoiceOver on the guest](native-voice.md). The cursor was
   routed to First before the scroll. The next press still delivered
   First on Rune. A new point query found Third. The two paths answer
   different questions about the same window.

   ```mermaid
   flowchart LR
       A["Activate First"] --> B["Scroll First out of view"]
       B --> C["Press again"]
       B --> D["Route back to pointer, then press"]
       C --> E["Rune delivered First"]
       C --> F["GPUI delivered no receipt"]
       D --> G["Both delivered Third"]
   ```
   Follow this with the [activation candidates](visible-press.md) and
   [receipt log](../scripts/explorer/raw/visible-press/). The two steps
   below describe the same cursor and scroll position at the start.

   ```mermaid
   flowchart LR
       A["First is hidden"] --> B["Press on First"]
       B --> C["Rune reveals First"]
       C --> D["Second press activates First"]
       B --> E["GPUI leaves First hidden"]
       E --> F["Second press has no effect"]
   ```

5. **The faster window and the slower reload.** Pair the
   [sequence diagram](catalogue-watch.md#what-changed) with the
   [raw runs](../scripts/explorer/raw/catalogue-watch/). In the seeded
   repeats, applying the reload took about 8 ms while total elapsed time
   rose by about 7 ms. The initial busy run shows why load matters.
   [Source discovery and verification](catalogue-recheck.md) separate
   the remaining work from registration and rendering. Include the
   rejected directory scan. Its lower pooled median for reading sources
   disappeared by the end of the apply step.

## Following a click through the system

In the [input study](input-route.md) one Rune block looks convincing in
isolation. With no intervention, dispatch followed mouse-up return by
20.307 ms. Suppressing one tick in a fresh process pushed that to 37.182 ms.
The [full figure](../scripts/explorer/figures/route.svg) shows why we kept
all six blocks. Five withheld ticks happened after dispatch. Those ticks
cannot explain the delay preceding dispatch. The
[generator](../scripts/explorer/figures/route.py) reads the raw events,
including the offsets that can go negative. Use the [PNG](../scripts/explorer/figures/route.png)
at small sizes.

The [style follow-up](motion-route.md) changed a single Luau rule on
the same two release executables used for event timing. Show each
click as two endpoints in the [figure](../scripts/explorer/figures/motion.svg).
The time between them dropped from 432 ms to zero at the median on
Rune. With GPUI both endpoints already coincided. Archive the
[PNG](../scripts/explorer/figures/motion.png), [source](../scripts/explorer/figures/motion.py)
and [sample IDs](../scripts/explorer/motion-route/trials.csv). This is
the time spent settling on exact green, a stricter test than the earlier
green threshold.

## The cost of sharing a component

Keep the broad [review experiment](review-scale.md) separate from the
alternating repeat. In both builds, four consumers of a 1,024-row virtual
list built 256 rows in total. Four consumers of a dense 96-row list built
384. All 48 four-consumer snapshot callbacks in the first study took
longer than 8.33 ms. The [figure](../scripts/explorer/figures/scale.svg)
separates the two callbacks. It uses a logarithmic scale because some
small cases took a tenth of a millisecond and one large call took 174 ms.
Preserve the [generator](../scripts/explorer/figures/scale.py),
[PNG](../scripts/explorer/figures/scale.png) and
[all phases](../scripts/explorer/raw/review-scale/samples.csv).
The hosts ran under changing load. A release build and a real editor
session are still needed before quoting a frame-rate impact.

In the [repeat](review-scale.md#alternating-comparison), removing a
second copy of the checked tree lowered job preparation from 3.48 to
1.24 ms on GPUI and 5.01 to 1.29 ms on Rune. The [run-order plot](../scripts/explorer/figures/repeat.svg)
shows the larger cost of collecting the original snapshots. The GPUI
ready reply actually slowed by about 10 ms at the median. Keep the
[PNG](../scripts/explorer/figures/repeat.png), [generator](../scripts/explorer/figures/repeat.py)
and [repeat logs](../scripts/explorer/raw/review-scale/repeat/) together.

## Four follow-ups for the article

Start with the [three keyed rows](sibling-motion.md). A single Luau
update lets one control respond immediately while its neighbors fade.
The [sample plot](../scripts/explorer/figures/siblings.png) uses a shared
clock so an author can see when a delayed first sample conceals a fade.
Keep the [generator](../scripts/explorer/figures/siblings.py) and
[trial table](../scripts/explorer/sibling-motion/trials.csv) with it.

Then ask when the click got to Luau. In the [Rune experiment](input-pacing.md)
declining a display-link start advanced early dispatch by a paired median
11.39 ms, but moved the first changed callback by only 0.82 ms. Use the
[scatter plot](../scripts/explorer/figures/pacing.png) and its
[generator](../scripts/explorer/figures/pacing.py) to explain why an earlier
message alone is insufficient. Keep load and link state in the caption.

For the [review guard](capture-budget.md), show the [24 captures](../scripts/explorer/figures/budget.png)
alongside the [one-tree passes](../scripts/explorer/raw/capture-budget/core.csv).
The [generator](../scripts/explorer/figures/budget.py) separates the
original formatter, new counter and first copy. Include the eight new
captures over budget. Check toolchain parity again before publishing.

For [accessible controls](listener-press.md) show where a hidden Link
could still activate. The two paths shared one missing eligibility test.
The [test matrix](../scripts/explorer/raw/listener-press/summary.json)
and [candidate](../scripts/explorer/listener-press/gpui.patch) describe
a headless test, pending custom control and OS validation.

```mermaid
flowchart LR
  A[AccessKit action] --> B{Click?}
  B -->|No| C[Existing action route]
  B -->|Yes| D{Current enabled Click target with visible bounds?}
  D -->|No| E[Ignore stale or hidden target]
  D -->|Yes| F{Explicit listener?}
  F -->|Yes| G[Invoke listener once]
  F -->|No| H[Press inside clipped bounds]
```

## When a faster result needs a second check

The [Rune timeline](../scripts/explorer/figures/restart.png) follows the
same changed pixels from a tagged commit to the capture callback. Use
the [generator](../scripts/explorer/figures/restart.py) with the
[per-launch evidence](../scripts/explorer/input-restart/routes.csv).
Five short-gesture pairs met the same stopped-link condition. Declining a
restart advanced dispatch by 23.21 ms at the paired median. Each time it
also put two commits less than one nominal refresh period apart. Keep
the [full schedule and spacing table](input-restart.md) beside the result.
This is a reason to separate input handling from frame submission. A
physical display might behave differently.

The [GPUI comparison](../scripts/explorer/figures/controls.png) tells a
different story. Adding eight cases exposed a regression in a patch that
passed every previous case. A custom hook needs to see its original
rectangle. A synthetic accessibility child can legitimately receive a
listener callback even when it has no pointer target. The
[figure source](../scripts/explorer/figures/controls.py) reads the same
four test logs used for [patch verification](custom-press.md).

## A fast capture can still feel slow

Use the [release plot](../scripts/explorer/figures/release.png) to show
why we changed priorities. The debug timings suggested that even the
faster check might take longer than a frame. In release the slowest
optimized capture took 2.62 ms. The full preview still took a median
45.38 ms on GPUI and 42.42 ms on Rune. The [generator](../scripts/explorer/figures/release.py)
calculates a worker share for every preview before summarizing. Keep
the [release inputs and process order](capture-release.md) alongside
it. Never add stage medians to reconstruct total latency.

## Three checks that changed the story

1. [Worker replay](../scripts/explorer/figures/worker.png) shortened
   the wait while increasing total draw time. In the four-consumer
   release harness the median reply fell from 34.16 to 21.62 ms.
   Summed tree reading per preview rose from 19.33 to 21.06 ms and
   bytecode misses per process rose from 10 to 32 in 144 lookups.
   Pair the [chart generator](../scripts/explorer/figures/worker.py)
   with the [individual draws](../scripts/explorer/raw/replay-stages/draws.csv).
   Faster wall time alone doesn't settle the cost of a helper on a busy desktop.
2. [Which button heard the press?](../scripts/explorer/figures/overlap.png)
   Start with the guest's 16 successful OS returns. Reveal the application
   callbacks one column at a time. Four of eight requests in the previous
   build reached at least one unintended control. The new fallback declined
   a blocked target and preserved the exposed edge for the pointer.
   The [generator](../scripts/explorer/figures/overlap.py) reconstructs
   deliveries from the [guest events](overlap-press.md).
3. [Rune input order](../scripts/explorer/figures/drain.png) shows why a
   successful experiment can rule out its own implementation. Forcing the
   display link to fail changed frame spacing. A separate candidate handles
   one eligible press early and waits for permission to draw. Use the
   [diagram source](../scripts/explorer/figures/drain.py) and [runtime
   checks](input-drain.md) alongside the [guest diagnostic](input-restart.md).
   Keep the diagnostic separate from the matched window trial below.

## What the next action revealed

1. [Reading a view](../scripts/explorer/figures/reader.png). The faster
   field scan looked promising. At the boundary a reviewer experiences,
   the first run had a slightly longer median wait. Show the first
   result beside the [repeat](reader-replay.md) and explain why each
   process contributes three related previews. The [generator](../scripts/explorer/figures/reader.py)
   draws profile, reply and paired replay measurements separately.
2. [Typing after an accessibility press](../scripts/explorer/figures/focus.png).
   Each row ends with the same letter. It reached the draft in four
   additional cases after binding the fallback to the requested control.
   The [recording](press-focus.md) and [generator](../scripts/explorer/figures/focus.py)
   preserve the exception for an explicit focus request on a disabled
   control. Test with a VoiceOver user before drawing conclusions about
   navigation.
3. [A click has several clocks](../scripts/explorer/figures/window.png).
   All six short Rune clicks reached the early path on the candidate.
   Median paired dispatch advanced 20.91 ms. The median commit moved
   3.09 ms later and the capture callback moved 0.98 ms earlier. Show
   the dots, including the long-hold outlier. Use the [generator](../scripts/explorer/figures/window.py)
   with the [guest protocol](drain-window.md). Do not turn dispatch
   savings into a claim about when a person saw a change.

## Three boundaries that mattered in live use

- **From worker to window.** Put the [paired reader chart](../scripts/explorer/figures/hosts.png)
  next to [the two clocks](../scripts/explorer/figures/variance.png).
  Four GPUI wins out of eight and five Rune wins leave room for a
  wide range of outcomes. Some of the slowest reads also had the
  slowest preceding Luau calls. Explain the unit of analysis using
  [one launch](reader-hosts.md) before showing aggregate medians.
  Keep the [pair generator](../scripts/explorer/figures/hosts.py)
  and [scatter plot](../scripts/explorer/figures/variance.py) together.
- **From dispatch to useful work.** The previous click only changed a
  color. A [ranked search](drain-async.md) put a warm worker behind the
  same click. The first changed capture arrived a median 40.39 ms
  earlier after short releases. Show the [six paired paths](../scripts/explorer/figures/async.png)
  beside the long-hold control and distinguish algorithm time, frame
  admission and capture. The [generator](../scripts/explorer/figures/async.py)
  includes the late final color to show the cost of animation.
- **From disabled to enabled again.** Ask whether a button should
  fire when released after a disabled frame. The [focus matrix](../scripts/explorer/figures/policy.png)
  compares guest behavior first, then the separate held-press test.
  Include [the failures](focus-policy.md) and the [generator](../scripts/explorer/figures/policy.py).
  The patch cancels an interrupted gesture. It leaves navigation
  policy to the component.

## What survived a second look

- **The order of measurement mattered.** Reuse one Luau value and
  [swap the two readers](../scripts/explorer/figures/paired.png).
  The new reader won in every warm process in either order. The
  [duplicate reads](../scripts/explorer/raw/reader-paired/controls.csv)
  show why the first draw needs its own analysis. Keep the
  [generator](../scripts/explorer/figures/paired.py) with the
  [protocol](reader-paired.md). The 7.60% median saving belongs to the
  traversal alone. The live window comparison remains inconclusive.
- **A faster dispatch reached a busy worker.** Pair the single search
  with [the two bursts](../scripts/explorer/figures/stream.png). All six
  dispatch medians improved, yet only two worker medians improved.
  Show the [individual clicks](../scripts/explorer/drain-stream/events.csv)
  and [the wait by position](../scripts/explorer/figures/burst.png).
  By the eighth click the median wait to start work exceeded 100 ms
  on the candidate. Keep the [position plot](../scripts/explorer/figures/burst.py),
  [paired chart code](../scripts/explorer/figures/stream.py)
  and [workload](drain-stream.md) with the chart. A queue can outlive the
  gesture that started it.
- **The same button can lose permission mid-press.** Read the [counter
  changes](../scripts/explorer/figures/interrupt.png) from left to right.
  The disabled frame should cancel only the held action. The [macOS
  guest and headless runs](button-interrupt.md) agree. The
  [generator](../scripts/explorer/figures/interrupt.py) subtracts successive
  [counter values](../scripts/explorer/raw/button-interrupt/samples.csv)
  because the guest window stays open across cases.

## When one handler survives

The first fix worked on the disabled Luau button. Change the test to
leave drag enabled while click disappears and the stale action returns.
The [callback matrix](../scripts/explorer/figures/bindings.png) shows
why we separated those permissions. Use the [case definitions](../scripts/explorer/gesture-bindings/bindings.rs)
and [chart generator](../scripts/explorer/figures/bindings.py) with
the [GPUI study](gesture-bindings.md). Pair this with [Rune's 48-move
sequences](drag-order.md) to explain the distinction between preserving
an active drag and starting one from a stale press.

## Where the head start went

At an 8 ms service target the worker usually had room before the next
click. At 65 ms the previous job often still held the queue. Show the
[six pairs at each target](../scripts/explorer/figures/service.png)
beside the [earlier burst](drain-stream.md). In the slower condition the
worker finished 5.71 ms earlier even though dispatch advanced only
0.71 ms. The delay behind the previous publication moved the most.
Keep the [observed intervals and deadline overshoot](../scripts/explorer/drain-control/events.csv)
in the story. Both can accumulate through the burst. The [study](drain-control.md)
and [generator](../scripts/explorer/figures/service.py) preserve the
limits of the comparison.

## One faster stage, two different outcomes

We first read the same value twice. That held the input still, but no
ordinary frame does that work twice. [Alternating the reader](reader-alternate.md)
kept both implementations in the same process while doing a single
traversal per draw. In 15 of 16 launches the new reader took less time.
In the [four rows of clocks](../scripts/explorer/figures/alternate.png)
the last row changes the conclusion. We saw an earlier color change in
seven GPUI launches and two Rune launches. Follow a click past traversal
before assigning the difference to rendering or display scheduling.
Keep the [generator](../scripts/explorer/figures/alternate.py) with the
[paired observations](../scripts/explorer/raw/reader-alternate/pairs.csv)
and the [timestamps](../scripts/explorer/raw/reader-alternate/samples.csv).

## A second action and a second listener

On Rune we first knew only that two actions were queued. Plot [all
256 clicks in order](../scripts/explorer/figures/queued.png). Every early
press came in the second burst. In 17 mixed queues a hover followed the
release. In a [separate test](../scripts/explorer/raw/hover-order/regression.patch)
that handler read the state the press had changed. Dropping the hover
would remove an observable action.

GPUI had a related problem. A drag listener kept an old mouse press
alive after its click handler disappeared. Use the [live callback
matrix](../scripts/explorer/figures/live_bindings.png) to show which
presses should survive. A replacement during a continuous binding
takes effect. A binding that disappears and returns requires a new
press. Keep the [GPUI generator](../scripts/explorer/figures/live_bindings.py)
and the [Rune generator](../scripts/explorer/figures/queued.py) together
with the [guest cases](binding-window.md) and [queue records](drain-identity.md).

## The observer had a clock of its own

Start with the [stage clocks](../scripts/explorer/figures/clocks.png).
The observer had verified the changed patch about 13.5 ms before the
stream's display timestamp on a typical warm draw. [That run](reader-display.md)
found a roughly 0.21 ms saving in Luau traversal on each host.

Then show the [same selections across three runs](../scripts/explorer/figures/offset.png).
The diagonal comes from subtracting the time of the click from the next
display label. With equal spacing between labels, clicking later looks
faster. [Scheduling the next click](reader-offset.md) by the prior label
gave 163 of 192 pairs with equal spacing. The reader saved CPU time at
both offsets, while the latency comparison changed direction on both
hosts. Keep the [clock generator](../scripts/explorer/figures/clocks.py),
[spacing generator](../scripts/explorer/figures/offset.py) and
[all 576 pairs](../scripts/explorer/tables/reader-spacing.csv) together.

## The trace that exposed a motion bug

We added an image ID to find out where the [Luau saving](reader-submit.md)
went. The [stage chart](../scripts/explorer/figures/metal.png) ends the
CPU measurement at submission. The surprise was how often Rune submitted
again. Disabling animations still left a row pink on the first frame.
Show the [four windows per condition](../scripts/explorer/figures/instant.png)
alongside the [headless regression and guest notes](reader-motion.md).
Keep the two remaining submissions and the missing trace in the story.
Save the [stage generator](../scripts/explorer/figures/metal.py) and
[motion generator](../scripts/explorer/figures/instant.py) with it.

Two other controls changed the interpretation of a promising median.
[Balancing build order](binding-cost.md) reduced the apparent GPUI
redraw differences to less than a microsecond. Put the [dense grid](../scripts/explorer/figures/dense.png)
beside the [input bursts](../scripts/explorer/figures/arrivals.png).
In [Rune](drain-arrival.md) earlier sends and [prior service overruns](serial-service.md)
both mattered. Preserve the [grid source](../scripts/explorer/figures/dense.py)
and [burst source](../scripts/explorer/figures/arrivals.py) with the data.

## One extra wake and one wrong assumption

Use [the wake trace](rune-wakes.md) to show why a poll has to run even
when the picture stays the same. The second main wake had no such job.
Pair the [four fresh comparisons](../scripts/explorer/figures/wakes.png)
with [all eight pairs](notify.md), including the higher motion-on count.
The [hardware control](reader-hardware.md) explains why a GPU timestamp
cannot settle a question about a visible frame. Show the [loaded run](../scripts/explorer/figures/deadlines.png)
alongside the repeat where no GPU ends were late. Keep the [wake](../scripts/explorer/figures/wakes.py)
and [deadline](../scripts/explorer/figures/deadlines.py) chart sources.

Keep two corrections in the story. [One apparent gap](trace-guest.md)
was a Metal log inserted inside a Rust record. The action still arrived.
[One passing local keyboard test](binding-suite.md) expected the opposite
of upstream behavior. Include the failure before showing the corrected
patch. Keep the earlier results attached to the build that produced them.

## What a second window and a second clock changed

[One fewer wake](notify-repeat.md) sounds like a simple result. Counting
only after the observer saw the color made it look like half the work
disappeared. Counting the entire click interval showed three submissions
becoming two. Show the [motion split](../scripts/explorer/figures/cadence.png)
([source](../scripts/explorer/figures/cadence.py)) beside the same-build
control. We have evidence for the instant path. Animation needs its own
investigation.

The risk was a stale [second window](notify-peers.md).
[Separate the two windows](../scripts/explorer/figures/peers.png)
([source](../scripts/explorer/figures/peers.py)) and show where the eight
commits went. The totals for the peer stayed the same, and the content
check on both windows is what makes that useful evidence. For GPUI,
show the [interrupted key sequence](binding-verified.md) beside its
continuous counterpart. The correct action depends on the lifetime
of the binding, even when the key changes.

[Show all 32 paired states](../scripts/explorer/figures/present.png)
([source](../scripts/explorer/figures/present.py)). The first pilot
cut Rune off early. Waiting for receipts fixed the test. The
[marker](reader-present.md) identified the submitted state even when
the host produced multiple copies. The warm states occupied 32 GPUI and
429 Rune buffers. The measurement adds a readback to each acquisition.
A faster first submission, more copies and missing physical display
times can all be true at once. Keep the hardware question open.

## Editing the layout without opening the conversation

![Measured Relay label bounds](../scripts/explorer/figures/relay.png)

Use the [Relay story](relay-integrated.md) to explain what a host
can grant. A reader asked to move the time below a name. Opening the
conversation stayed private. The agent received one choice only where
it would matter. A static search field shifted the preview, so show
the measured row bounds and the absolute offset together. The
[second author](relay-transfer.md) was another agent. A human adoption
study remains open.

Keep the [activation control](relay-idle.md) beside the original two
paints per second. The test window never sent the focus-out event.
Also keep the [600 release samples](relay-runtime.md) separate from
the headless pixel pairs. The former stop before rendering.

## When measuring a view changed it

![Measured hits before and after filtering](../scripts/explorer/figures/hit.png)

At 280 pt the edit left the timestamp inline. Why did 76 pixels change?
The [third capture](visible-integrated.md) revealed that the first
and last frames matched. The picker had restarted a fade. Include the
opacity trace, the failed run and the new zero-change control together.

Pair the [Explorer decision](../scripts/explorer/figures/visible-studio/gpui-proposal.png)
with the [Inbox draft after undo](../scripts/explorer/figures/visible-studio/rune-inbox-restored.png).
Explain how the checked label replaced a parallel implementation of
the layout. A [changed-input test](visible-review.md) proved which
component supplied the text. Keep the [guest focus discrepancy](visible-native.md)
and the extra GPUI paint in the limitations. The recorded operator
was a driver and the composition probe used marked text directly.

## Two different meanings of selection

Pair [GPUI before approval](../scripts/explorer/figures/unified-integrated/preview.png)
with [Rune after undo](../scripts/explorer/figures/unified-native/restored.png).
The reader and the inspector name different threads. An ordinary click
opens the second one. A layout pick returns its identity and leaves
the first draft in place. Show why the original inspector's report would
have crossed that boundary. Include the [sequence diagram and four
click runs](unified-integrated.md), including the change in sign between
the two final batches. Ask a person what they expect undo to remove
before describing this as intuitive.

## The draft survived. Where did the next key go?

Use the [Relay diagram and pixel controls](transfer-integrated.md) to show
why an agent can move a timestamp without permission to read a conversation.
Show the [two view causes](transfer-replay.md) side by side. Even when the
geometry agrees, the last recorded cause can differ. In a second panel,
show the [Studio typing traces](transfer-native.md) immediately after a
decision and after clicking back into the draft. Distinguish persistence of
the text, delivery of the next key and what accessibility clients report.
The guest evidence is scripted. Reserve claims about expectations for
independent observations.

## Before publication

- Repeat the native launch and interaction trials on the tagged build.
  Record hardware, load, binary hashes, sample count, timing boundaries,
  failures and p95. Separate host, VM, simulated and physical results.
- Capture the approved edit and undo in a real app on both renderers.
  Include a refusal or conflict and what state survived each reload.
- Revisit all seven recommendations. Record which Luau declarations
  transferred to another app, which needed host work and what remains open.
- Preserve new observations and figure revisions under fresh names.
  [Rebuild and verify the archive](renderer-benchmarks.md#rebuild-and-retain)
  and save a dated ZIP outside the build tree. Review paths, images and
  traces for private information before publishing.
