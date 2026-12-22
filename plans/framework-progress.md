# How far can an agent get with Moonframe?

[Rune and GPUI benchmark archive](renderer-benchmarks.md) · [Chart data](../scripts/explorer/tables/comparisons.csv)

## Status update after PR #455 and PRs #459–#464

18 December 2026 (`c8c7d74b`). Six desktop interoperability PRs ([#459](https://github.com/moonframehq/moonframe/pull/459)–[#464](https://github.com/moonframehq/moonframe/pull/464)) and the four converged v2 tracks ([#455](https://github.com/moonframehq/moonframe/pull/455)) merged to `main`.

### What shipped

- **Desktop interoperability (`desktop/01-contracts` through `desktop/06-player`, PRs #459–#464):** Scoped object/command contracts, isolated WAV preview, verified Cabinet selection offers, supervised Unix playback peer transport, Luau desktop command validation with private reply routing, and end-to-end Cabinet → Player playback on both GPUI and Rune.
- **Track 1 · Reusable review controller ([v2-track1-reusable-review.md](v2-track1-reusable-review.md), PR #455):** Converged `live_studio`, `live_explorer`, and `relay` onto one monotonic `ReviewController<A>` + `ReviewAdapter` contract (`Ready → Checking → Previewing → Approved → Written → Loaded / Closed`) and shared declarative `confirm.luau` summary shell with zero app-specific Rust dispatch. Track 8 extends this with `PatchReviewAdapter` ([v2-track8-general-edits-actions.md](v2-track8-general-edits-actions.md)) for general bounded Luau span/anchor/property edits on any module or shared component.
- **Track 2 · Unfamiliar-agent & intent trial ([v2-track2-agent-trial.md](v2-track2-agent-trial.md), PR #455):** Two-phase inspect-then-decide client (`LayoutDiagnosis`, `EditOffer`, `Inspection::propose_choice`, `Proposal::check_outcome`) over the full public NDJSON `WindowAgent` protocol in `live_explorer` on both GPUI and Rune, including negative controls (0 proposals on explain-only, already-visible, and missing-value cases) and post-reload verification on the new revision.
- **Track 3 · Deep causal introspection ([v2-track3-causal-introspection.md](v2-track3-causal-introspection.md), PR #455):** Revision-bound `explain` v2 (`Workspace::explain_causal` / `explain_causal_hit`) replacing `winning_style` and `allocated_bounds` unknowns with on-demand `StyleProvenance` (full `Stylesheet::resolve_in` precedence + inheritance), renderer `LayoutObservation` (bounds, visible rect, clip edges, occlusion, label clipping, focus on GPUI and Rune), and structured `CauseProvenance`, while keeping `presentation` honestly `unknown`.
- **Track 4 · Native focus/AX parity & physical-Mac 120 Hz evidence ([v2-track4-native-perf.md](v2-track4-native-perf.md), PR #455):** Fixed Rune post-review button focus loss (`.preserve_focus_on_press(true)`), fixed GPUI `AXFocusedUIElement` forwarding (`GPUIView` → `AccessKitSubclassOfNSView`) and multiline `AXTextArea` exposure, verified real macOS dead-key IME and uninterrupted typing across Reject → Approve → Reload → Undo on both hosts, and collected physical 120 Hz ProMotion/Studio Display measurements.

### Updated scorecard: four conditions for calling the vision demonstrated

| Condition | Status after PR #455 & PRs #459–#464 | Honest remaining gap |
| --- | --- | --- |
| 1. **Observe one uninterrupted session** | Automated two-phase unfamiliar client passes positive + negative controls (explain-only, visible, missing value) over public NDJSON on GPUI & Rune with 0 needless proposals. | Still needs an unscripted live human + general LLM agent trial without pre-bound choice lists. |
| 2. **Follow the evidence** | `explain` v2 binds picked instance + revision to real allocated bounds, clip/occlusion flags, winning style rule, and cause/provider ancestry on both hosts; `presentation` remains honestly `unknown`. | Physical pixel presentation timestamps remain uninstrumented; multi-turn state-diff provenance is still in progress. |
| 3. **Let the person decide** | Monotonic `ReviewController<A>` + `confirm.luau` + `PatchReviewAdapter` handle reject, disk conflict, stale peer, apply, and byte-exact selective undo preserving live state, focus, and AX on GPUI & Rune. | Windows `commit_reviewed` path is implemented in `source_files/commit/windows.rs` (awaiting `source_files.rs` + `REVIEWED_WRITES` gate enablement); human UX study remains open. |
| 4. **Test the framework** | Explorer, Relay, Studio, and general `PatchReviewAdapter` share one controller; Desktop Cabinet → Player proved cross-app command/object contracts; Track 8 wires shared `ui.declare_action` across toolbar/button, menu, shortcut, and semantic dispatch. | Broader adoption of `ui.declare_action` across remaining mods and cold-start optimization remain ongoing. |

### Updated scorecard: seven recommendations

| Recommendation | Status after PR #455 & PRs #459–#464 | Remaining gap |
| --- | --- | --- |
| 1. Shared semantics | Versioned projection + point hits + live bounds/clip/occlusion/focus observations on GPUI & Rune. | Physical frame presentation attribution. |
| 2. Identity and typed actions | `ui.declare_action` drives button, shortcut, shell `View` menu (with GPUI & Rune availability guard checks), AX, and `WindowAgent` in shell/Explorer/DevTools; Desktop scoped commands shipped. | Migrate remaining ad-hoc controls/menus in secondary mods. |
| 3. Explain why | `StyleProvenance`, `LayoutObservation`, `CauseProvenance`, guard inputs, and width decisions shipped in `explain` v2 with explicit `unknown` preservation. | State-diff causality across multi-message updates. |
| 4. Isolate and reproduce | Fresh-VM multi-consumer replay (`ComponentReplay`, `PatchReviewAdapter`) + portable Relay/palette replay with intercepted effects. | Longer multi-step input/event sequence replay. |
| 5. Discover and operate | Two-phase unfamiliar client inspects, diagnoses, declines negative controls, proposes opaque keys, and verifies loaded revisions on GPUI & Rune. | End-to-end free-form LLM trial on a live app. |
| 6. Push Luau | `ReviewController<A>`, `PatchReviewAdapter`, `ui.width_decision`, `ui.declare_action`, and `desktop = { commands }` transfer across Explorer, Relay, Studio, DevTools, and Player with no app-specific Rust dispatch. | Keep complex editing policies declarative as surface grows. |
| 7. Language decision | Luau stays validated across both engines and all desktop/review tracks. | Revisit only if independent authoring surfaces a recurring barrier. |

---

17 December 2026. Reviewed [PR 440](https://github.com/moonframehq/moonframe/pull/440)
through [`12d713d0`](https://github.com/moonframehq/moonframe/commit/12d713d08fe9406997de21295559bd53bd9c2d3b)
and rechecked the local work after the main merge at `451d5043`.
The [desktop discussion](https://chatgpt.com/share/6b1f9fe1-15c8-83e8-b1d2-3ec56a06a2d2)
started with the speed and qualities developers valued in earlier frameworks.
The [follow-up](https://chatgpt.com/s/cx_6b1fa48ceffc819182fdf232d2b162f2)
asked whether a person could use an agent to inspect and modify a running
application. The [plan](semantic-runtime.md#seven-recommendations-in-implementation-order)
kept Luau and both renderers. Explorer provides a repeatable workload.

## Decision after the live Explorer trial

The strongest result is selective undo. The missing proof is whether a
person and an unfamiliar agent can discover the right change in an ordinary
running app. Keep the next work on that question. A successful review of
a preset change is only one part of the answer.

The [native test](vision.md) starts from a point on a draw and supplies
the desired edit. The [interactive example](../examples/live-explorer/README.md)
accepts a question but starts from a selected row. Its [host](../crates/moonframe/examples/live_explorer/window.rs)
knows the owner, list, action, property and editable constant in advance.
Its [client interface](../crates/moonframe/examples/live_explorer/peer.rs)
can return a number or decline. It cannot discover the row or verify the
loaded result itself. Counting those two runs as one independent success
would hide the work still done by the host.

**Control on 17 December.** We held the selected file, 239 pt pane and
240 pt rule fixed in Rune. We typed two different requests. The same
scripted client proposed 232 pt for both “Explain only. Leave the layout
unchanged.” and “Please show the file sizes without widening this pane.”
Neither proposal was approved. A null reply left the layout alone but
erased the explanation. The local example now keeps the evidence on
decline. Its separate **Explain only** command produced the same image
with zero client requests. That control separates local inspection from
requesting a proposal. Understanding a free-form question remains untested.

### Conditions for calling the vision demonstrated

1. **Observe one uninterrupted session.** Hand a fresh agent only a
   connection, a user pick and a question. Give it no repository, answer
   or test driver. Vary the wording, include an explanation-only request,
   a missing value and an already visible value. Record unnecessary
   proposals and interventions as failures even if no write occurs.
2. **Follow the evidence.** Bind the picked instance and draw to the
   actual allocation and ruling predicate. A supplied width describes
   intent. Show where it came from or label that part unknown. Compare
   the live component, including a long filename, to the isolated replay.
3. **Let the person decide.** Observe a rejection and a fresh approval,
   then verify the effect through the same public connection. Restore
   only the edit after more work. Record focus, selection, opened folders,
   source bytes and the result after reopening. Repeat on GPUI and Rune.
4. **Test the framework.** Reuse that path on a populated second app
   whose layout actually needs fixing. Allow new Luau declarations and
   explicit host grants. Count any new application-specific Rust dispatcher,
   client branch or hand-built preview as a gap in the abstraction.

The [seven recommendations](#seven-recommendations-revisited) still guide
the design. The [desktop checks](#desktop-guarantees-to-keep-testing) apply
throughout, including an idle window, a slow peer, native text input and
accessibility. Keep display-rate claims separate from headless draw results.

## Next milestone

**Can a person fix the missing file size in a running app and undo only
the edit?** Use the [original Explorer story](../docs/philosophy.md) to
decide what to build next. Keep Luau, GPUI and Rune. Prioritize only gaps
that block this journey, its desktop quality or its reuse in a second app.

Give an unfamiliar agent a connection to a consenting app, a point picked
by the person and one request. “Why did my file sizes disappear? Keep them
visible without widening this pane.” Withhold the component name, source,
threshold, command sequence and expected answer. Use synthetic files in a
live project. Run the whole session on each renderer.

1. **Find and explain.** Identify the exact row and draw, distinguish a
   missing value from a hidden one and show how the measured pane width
   led to the decision. Check a wide pane too. If the goal is already met,
   explain that and make no edit. Report unknowns when evidence is missing.
2. **Try and decide.** Discover the permitted change. Show the actual
   component at the current and neighboring widths, including any tradeoff
   in filename space. Let a person reject it, then approve a fresh preview.
   Verify that rejection and a stale approval leave the project untouched.
3. **Keep working.** Verify the result in the same window after reload.
   Open two folders, change the selection and undo the edit. Check the old
   layout, both folders, selection and keyboard focus. Reopen to verify the
   source change was reversed. Replay the original decision after exit with
   authorized inputs, effects intercepted and the measured allocation intact.
4. **Prove it transfers.** Repeat with a populated Relay sidebar and a
   demonstrable layout need. Use the same review controls and protocol,
   with Luau declarations and no new app-specific Rust dispatch. Keep
   conversation IDs and the authority to write inside the trusted host.

Keep the agent transcript, human decisions, before and after draws, rejected
attempts and raw timings together. Check keyboard, accessibility and input
method behavior, idle redraws and a second window during a slow operation.
Require physical display measurements for any claim of 120 Hz performance.

### What the current tests establish

The [live Files example](../examples/live-explorer/README.md) now lets
a separate process propose a width from the public choices. Both windows
ran rejection, a fresh suggestion, apply, later navigation and reviewed
undo. The deterministic client chose 232 pt. The local path also exercised
220 pt. The window decisions were automated. A fresh agent and a person
still need to try the workflow without a supplied solution.

The [native Explorer tests](vision.md) passed again on both renderers.
At 239 pt the 240 pt rule hid the size. Changing it to 220 pt showed the
size. Undo preserved two open folders and the selection of `docs/notes.txt`.
The [driver](../crates/moonframe/src/e2e/files_vision.rs) supplies the
answer and review decisions. The receipts establish draw, with presentation
unsupported. The standalone actions example found three Explorer actions
but offered no layout edit. Its provider-free Relay capture replayed with
zero inputs. That match says nothing about reproducing a populated row.

### After the Relay transfer

The [integrated run](transfer-integrated.md) builds on the main merge at
`451d5043`. A host can offer one private Relay edit, present three checked
layouts and refuse a stale approval. Fresh Luau processes reproduced the
placement. At 260 pt the initial timestamp bounds already ended at x = 243
on both hosts. The run demonstrates relocation. Bounds alone cannot tell
us whether the original time was readable. Use the following work to check
the same journey in Relay once it works in Explorer.

1. Connect the trusted preview and review controls to a running Relay
   window. Try an independent client with only a connection and a goal.
   The current test uses exact host-declared wording and scripted decisions.
2. Extend the [replay](transfer-replay.md) from the measurement message
   to the layout allocation that produced it. Keep the winning style
   unknown until it can be observed. Explain intervening updates after
   reload without recording private payloads.
3. Set a focus policy for the return from review. [Guest typing](transfer-native.md)
   reached the GPUI draft directly. Rune required another click. Recheck
   with a real input method, then run the [human trial](../scripts/explorer/transfer-native/trial.md).

## Relay acceptance criteria at 12d713d0

**Can someone change Relay’s layout without opening a private conversation?**
The [Studio journey](unified-integrated.md) works on GPUI and Rune. It keeps a
draft through inspection, rejection, approval and undo. The [example host](../crates/moonframe/examples/live_studio/host.rs#L67)
chooses between two known components in a [temporary project](../crates/moonframe/examples/live_studio/project.rs).
Every review decision so far was scripted. A third entry in that switch
would teach us little about the framework.

Two paths need to meet. [Studio’s picker](unified-pick.md) returns a public
action and ID to the same owner. [Relay’s private layout offer](relay-offer.md)
deliberately has no row action. The trusted host can identify the row by
[point](visible-pick.md) and expose a layout choice without disclosing a
conversation identifier. Reuse the review UI across these permission
boundaries. Keep the private hit and the authority to write in the host.

1. **Transfer the workflow.** Give an unfamiliar client the live connection
   and the request “Keep the time visible in a narrow sidebar.” The host
   may grant a bounded edit. Supply no owner key, file, row ID or patch
   to the client. Require discovery, an explanation, the actual inert
   candidate and a visible review of every affected consumer. A changed
   peer must invalidate approval. Verify unchanged permissions and no
   conversation activation on both hosts.
2. **Make the explanation reproducible.** At 260 pt show where the width
   came from and why the proposed 280 pt rule moves the time. Use 280
   and 320 pt as controls. Connect the pick, cause, preview and loaded
   result to their revisions. After exit, replay the permitted case with
   effects intercepted. Name any missing input. Use synthetic messages
   for the portable test and keep private values out of the recording.
3. **Observe someone doing it.** Start with Studio while Relay integration
   is under way. Ask a person to keep writing while changing the layout.
   Record what they expect to change, where focus goes, what they reject
   and what undo preserves. Then repeat in Relay. Verify native focus,
   keyboard and input method behavior. Measure on a physical display
   before claiming the 120 Hz target.

| Original recommendation | Evidence today | What would close the gap |
| --- | --- | --- |
| 1. Shared semantics | [Versioned projection](seven-1.md) describes built public actions. Both hosts resolve point hits. | Tie actual visibility, accessible bounds and explanation to the same instance and draw. |
| 2. Identity and typed actions | [Typed rows](seven-2.md), pinned tabs, stale and disabled checks work. | Drive a pointer, shortcut, menu, accessible action and client from one declaration. Observe the provider result separately. |
| 3. Explain why | [Guards](explain-inputs.md) and [width rules](relay-runtime.md) explain declared decisions. | Follow an input change to the winning style and actual layout allocation. Preserve unknowns. |
| 4. Isolate and reproduce | [Three synthetic Relay cases](transfer-replay.md) reproduced placement after exit with effects intercepted. | Replay the original measurement and update sequence under explicit input grants. |
| 5. Discover and operate | A [fresh client](transfer-workflow.md) used a public request without a row ID or action grant. The live Explorer peer receives preselected choices. | Have an independent agent discover the operation, decline a needless edit and verify the result itself. |
| 6. Push Luau | [Typed declarations](seven-6.md) and width decisions serve existing components. | Transfer the review to another owner with no new app-specific Rust routing or duplicate preview. |
| 7. Language decision | [Ten paired tasks](owner-trials.md) support staying with Luau. | Revisit only for a recurring limitation. Measure corrections, tokens, allocations and readability with independent authors. |

### Fresh client check at 12d713d0

The default `just actions` fixture rejected invocation, explanation and
capture with distinct errors and left its catalogue unchanged. With
`--inspect --capture --operate`, `describe` advertised 12 methods. The
client found three Explorer actions, matched the saved draw, invoked the
advertised expand example once and received `stale` on retry. After
rediscovery, explaining the new file row gave the files read, update cause
and source line. Winning style, allocated bounds, presentation, availability
reason and effects were explicitly unknown. This fixture mounts the
[unframed Explorer](../crates/moonframe-docs/examples/actions.rs#L49).
Only the [framed version](../app/mods/explorer/main.luau#L375) declares
the width rule. A fresh client should never invent that explanation.

### Recheck on 17 December

The [25 exchanges](../scripts/explorer/raw/live/roadmap-v2.jsonl) use three
unchanged demo files, each copied to a fresh directory as `main.luau`.
The operator supplied the owner, as in the [earlier check](#transfer-check-on-16-december).
Use `just actions --app DIR --owner OWNER --inspect --operate --capture`
and follow the recorded requests with the returned revision. No named
guard input was granted. Each capture replayed with a current match.

* The palette child exposed two choices. Reload was disabled. Theme
  dispatched once. Reusing its revision failed.
* The tabs shell exposed four close actions. Closing the pinned tab
  failed, closing Docs dispatched, and the old revision expired.
* The accordion shell exposed zero actions despite having clickable
  headers. Respect that boundary. Reproducing a view does not grant
  permission to operate it.

Both native Explorer journeys and the disposable job-card apply and
undo passed again. Studio uncovered a [macOS adapter race](live-studio.md#adapter-recheck).
These tests use a trusted host with prepared inputs. The agent still
needs a host to offer an editable site.

### Acceptance results for the three tracks

[Results and reproduction](relay-integrated.md) · [Measured bounds](../scripts/explorer/figures/relay.png)

1. **Runtime and Luau.** A trusted host grants one numeric edit on a
   checked private row. At 260 pt a generic client requested a 280 pt
   threshold. At 280 and 320 pt the host refused a pointless offer.
   [Point hits](visible-pick.md) replaced the operator’s row lookup.
   The GPUI private hit API is internal. The public picker cannot access private rows.
2. **Preview and proof.** Candidate and live row geometry agreed on GPUI
   and Rune. An out-of-date peer invalidated approval. Fresh undo kept
   search and selection. The static input changed the vertical origin.
   The [Studio driver](visible-studio.md) tested rejection and approval
   in a visible review. Independent human review remains open.
3. **Native quality.** A blocked socket writer stayed blocked throughout
   the journey. A [test-window activation control](relay-idle.md) closed
   the apparent GPUI idle issue. A [guest test](visible-native.md)
   found that GPUI now exposes a named search field while the system
   still reports focus on the window. Reproduce with a real input
   method and a screen reader. The [32 paired states](reader-present.md) established
   submission order. All 732 presentation timestamps were zero.
   Physical latency remains unmeasured.

Keep the [regression cases](#regression-cases-and-open-experiments).

## Architecture verdict

**Keep Luau and both renderers.** The person pointing at a running app should
be able to ask why, try a change on real inputs and keep or undo it without
losing their work. The same path should work when the agent knows nothing
about the project beforehand.

The architecture holds up in the palette test. Luau declares the action
and display site. Rust verifies the picked instance, checks the host's
source grant and previews every loaded consumer. GPUI and Rune reload the
approved file in the same window. The [client](../crates/moonframe/src/e2e/palette_client.rs)
now distinguishes queueing, writing, loading and host observation of a draw.
It checks the loaded revision against the live public action. Only the
host sees the private text. Physical presentation remains unmeasured.

The [job card](authorized-edits.md) replaces the need for a bespoke
prefix rewrite with a host-selected literal and finite choices. Both
renderers kept a submitted job through undo. An [independent client](owner-trials.md#could-a-new-client-undo-the-change)
found a missing field in the undo contract. The unchanged program
completed both steps after we corrected the offer. A [fresh client](intent-client.md)
then used reviewed public descriptions to choose between opaque keys
and verified the result on the loaded revision. It still cannot prove
which text a person saw. [Guard inputs](explain-inputs.md) expose one
permitted boolean on a specific pick. [Native controls](native-acceptance.md)
establish disabled button semantics and identify the next performance
problem. On both renderers most launch time elapsed before the first build.
See the [seven recommendations](#seven-recommendations-revisited) and
[next milestone](#next-milestone).

### One session from a click through undo

We gave a [fresh client](../crates/moonframe/src/e2e/palette_client.rs)
a connection and the requested prefix. It received no project, command ID,
component name, path or prepared diff. A test operator clicked “Save first”.
The client used `describe`, `status`, `picked` and `explain`, then followed
the display key to the offered proposal. The [host](../crates/moonframe/src/e2e/palette_review.rs)
held the only approval channel. Its decision was scripted in a disposable
project. Even disconnecting both endpoints after submission left the source
unchanged until [host publication](../crates/moonframe-providers/tests/palette_review.rs).

Apply displayed “Unavailable: Save first”. Reordering the commands and
typing Backspace changed the reason to “Unavailable: Needs sync” and the
query to `ru`. A new pick, proposal and approval restored the original file
byte for byte. Both windows kept `ru`, focus and command B, and displayed
“Needs sync”. Return on B sent nothing to the parent. Return on A sent once.

| Track | What the integrated test establishes |
| --- | --- |
| [1. Identity](journey-1.md) | The host binds its own trusted component and loaded bytes to the current action pick. An identical instance key in another workspace fails. |
| [2. GPUI](journey-2.md) | The accessibility tree now includes the disabled row and visible reason without Click. An explicit disabled flag and OS behavior remain unverified. |
| [3. Explanation](journey-3.md) | An explicit text tag distinguishes the reason site from other labels. The client learns no reason text or private input. The guard's upstream inputs remain unknown. |
| [4. Review](journey-4.md) | All loaded consumers must preview the restricted change. Altered peers, disk conflicts and foreign undo requests fail. |
| [5. Protocol](journey-5.md) | The client can request one direction per grant. The wire carries no path, source, approval or write capability. |
| [6. Rune](journey-6.md) | All 21 first-draw glyph centers identified B, including 12 hits on ancestors. A real simulated click on the middle one resolved to B four frame calls later. |
| [7. Cost](journey-7.md) | Inspection added a median paired 0.180 ms on GPUI and 0.108 ms on Rune. No extra idle work appeared in these counters. Keep Luau. |

The [original exchanges](../scripts/explorer/raw/live/journey-protocol.jsonl)
match across hosts for all ten steps and end at a queue acknowledgement.
The [follow-up](review-outcomes.md) keeps the connection open to verify
the result. [Archive tests](../scripts/explorer/test_benchmark_archive.py)
check proposal IDs, original and loaded revisions, the sequence of outcomes
and absence of private labels on the wire. Both exercises used scripted approval.
The host supplied the allowed component and approved its entire baseline.
No independent author or general source editor was involved.

### Command palette results

The [original demo](agent-audit.md) replayed but advertised zero actions.
In the [new recording](../scripts/explorer/raw/live/seven-demo.jsonl),
the parent still exposes none. Its child offers two of nine commands.
`theme` succeeds, `reload` is disabled and the other seven stay private.
The client sees the guard result and source line. The display text
“Save changes first” stays out of the action report. After invocation,
the old revision fails and the earlier capture still replays.

The seven reports cover [public hierarchy](seven-1.md),
[typed rows](seven-2.md), [causal explanation](seven-3.md),
[cross-process replay](seven-4.md), [protocol discovery](seven-5.md),
[Luau bindings](seven-6.md) and [the language decision](seven-7.md).

The [same parent](../crates/moonframe-core/fixtures/command_palette.rs)
counts actual deliveries in [GPUI](../crates/moonframe/src/e2e/command_palette.rs)
and [Rune](../crates/moonframe-rune/src/tests/command_palette.rs).
Return on a disabled command sends nothing. Down then Return delivers
`theme` once. Typing expires the previous agent target. Both hosts
reject that target and accept the refreshed one. These are native host
tests in simulated windows. Two observations changed the implementation.

* Rune originally sent a bare string for a named field key. The palette
  ignored Down because it expects a message with the field value. Rune
  now uses the same input conversion as GPUI, including when text changes
  after the key binding was created. Consumers expecting bare strings
  for field shortcuts on Rune should read `msg.msg` and `msg.value`.
* GPUI removed the actions while the outgoing overlay was still painted.
  The test checks immediate revocation first and disappearance separately.
  The [integrated test](#one-session-from-a-click-through-undo) extends
  this with host review and a GPUI accessibility check.

### From a click to a reviewed change

We tested two parts of the workflow independently on both native hosts.
The first starts with a real pointer hit and no client knowledge of the
owner or target. The second starts with an authorized host that knows
the component and two independently authored changes. The [integrated test](#one-session-from-a-click-through-undo)
above connects these controls using the production component.

| Recommendation | What this round established |
| --- | --- |
| [1. Semantic model](pick-1.md) | A label can identify the public action that drew it. A private control or owner boundary stops inheritance. Remount and stale draw checks still apply. |
| [2. Actions and identity](pick-2.md) | GPUI kept the command ID and native Return binding after a reorder. Disabled Return reached the child once and the parent zero times. |
| [3. Causal inspection](pick-3.md) | A disabled declaration can report the availability callback's definition and candidate text sites. We still cannot infer which property supplied the reason. |
| [4. Isolation and review](pick-4.md) | A host can preview stateful consumers in fresh VMs. Missing grants, bypassing preview and a changed peer invalidate approval. |
| [5. Agent protocol](pick-5.md) | A scoped client can discover `picked` via `describe`, then use the reply for `explain`. The host must explicitly allow both operations. |
| [6. Luau on both engines](pick-6.md) | Rune preserved the query and cursor through both file changes. The first frame's animated bounds lagged the glyphs. The submitted Luau ran unchanged. |
| [7. Language decision](pick-7.md) | All four starter and edited sources matched the archived author trials byte for byte. Keep Luau and retain both submission styles for regression tests. |

The [GPUI](../crates/moonframe/src/e2e/command_palette/pick.rs) and
[Rune](../crates/moonframe-rune/src/tests/command_palette/pick.rs) tests
clicked the actual rendered label in a headless window. The host set the
grant. The [client](../crates/moonframe-core/fixtures/command_palette.rs)
used only the advertised request and the reply. All 11 request and reply
pairs [matched across hosts](../scripts/explorer/raw/live/pick-protocol.jsonl)
after checking each revision against its own capture and removing the tokens.

* Reload resolved to a disabled command. Inspection identified declaration
  line 166, guard line 170 and text sites 399 and 400. The test fixture
  has no shortcut. Invocation failed. Filtering then expired the hit.
* The private command produced no public identity. An omitted grant for
  the palette's `looks` input rejected the entire capture. The agent never
  received the visible reason. Reads and refusals requested no new frame.
* The [new replay run](../scripts/explorer/raw/live/pick-replay.json)
  repeated all 16 cases and 11 expected rejections with the updated Luau
  prelude. The [approved-input limits](seven-4.md#trust-and-limits) still apply.

Both original edits survived host preview, approval, publication through
the worker, watcher reload, reorder, new input and a newly approved undo.
After undo, the field kept `ru` and displayed the current reason “Needs sync”.
The next enabled Return reached the parent exactly once. These checks
exercise the host's review logic. The fixture supplies the candidate and
the test makes the approval decision.

### What the authoring trials establish

**All ten task categories now have paired submissions.** Two authors
each completed [six more controls](owner-trials.md) without corrections.
Those tasks share authors. The first four pairs used eight separate
sessions. In the
[tab trial](#independent-tab-submissions) both authors rechecked the pin
at dispatch and passed on their first attempt. The
[palette submissions](seven-7.md#independent-submissions) both passed
on their first try in all four looks. Each started with a prepared project.
[Two Inbox authors](inbox-attempts.md) changed a shared component.
Both edits survived [apply and undo on both hosts](inbox-native-review.md).
The reviewer now checks every loaded consumer of that component. The
second pane can invalidate the decision even when the first is unchanged.

Two earlier authors changed Files.
Each [first submission](files-attempts.md) passed. Both exact programs
then survived [review, reload and undo](files-native-review.md) on GPUI
and Rune. The authors could explain the highlight by reading the component.
Their pinned starter lacked the newer selection declarations. They also
had a prepared project, a known measurement cap and a checker. The host
made the final decision in a scripted test. We still need to establish
how independently a client can do this in an unfamiliar running app.

The [seven questions](#seven-questions-for-a-running-app) describe the
experience. The [seven recommendations](#seven-recommendations-revisited)
describe what to build. The [next milestone](#next-milestone) tests
whether an unfamiliar author can use the same path.

### What a fresh client actually learned

I repeated the [Explorer task](semantic-runtime.md#the-explorer-experiment)
and then used the same headless protocol on Inbox. Both were built from
the working tree on 15 December. These checks used synthetic inputs.

1. **Understand and operate.** With inspection, capture and operation
   enabled, I expanded `/sample/src`. My first attempt assumed the
   example's original verb, `open`. The [catalog](live-actions.md)
   offered `explorer.select` on `main.rs` and `explorer.open` on
   `readme.md`, consistent with [the editor's supported files](../app/mods/explorer/main.luau#L86).
   A client should read the catalog again after expansion. Inbox offered
   `inbox.open` for row 2. Both subscriptions saw the selection and both
   old invocations failed as stale.
2. **Explain.** The [repeat run](../scripts/explorer/raw/live/row-replies.json)
   reported `selected_item` and the files input for Explorer and `open_item`
   for Inbox. Both rejected the old revision. [Explorer](../app/mods/explorer/main.luau#L265)
   also declares `keyboard_cursor`. Pressing Enter can change that reason
   while keeping the same file highlighted. Query again when the revision
   changes. Inbox still lacks a source line. Winning style, allocated
   bounds and presentation remain outside the core explanation.
3. **Reproduce.** After the actions, each earlier capture replayed with
   `matches=true` and `current=false`. This is useful historical evidence.
   [Replay](capture-replay.md) compares a checked draw and its reads. It
   still needs a portable record of events, effects and environmental
   inputs to reproduce an interaction after the original process exits.
4. **Modify and prove.** `just live-edit` changed the size rule, preserved
   the selected file and both inbox selections, and undid the edits.
   The [driver](../crates/moonframe-docs/examples/live_edit/explorer.rs#L86)
   already knew the replacement and expected answers. With simulated
   widths it hid sizes at 239 and showed them at 240 and 241. I repeated
   the [GPUI](../crates/moonframe/src/e2e/explorer.rs#L211) and
   [Rune](../crates/moonframe-rune/src/tests/explorer.rs#L485) tests with
   `--nocapture`. Both passed after settling. On both, 241 → 239 still
   showed sizes on the first draw and 239 → 240 still hid them. The
   [native rectangles](live-width.md#which-files-draw-did-we-inspect) differed.
   The [review trials](review-session.md#follow-the-receipt-to-the-tree)
   again distinguished approval, conflict and replacement in the loaded
   tree. No trial joined that approval to a displayed pixel.

### Desktop guarantees to keep testing

The [original performance contract](semantic-runtime.md#measurement-contract)
still stands. The [release shell result](incremental-reload.md) measures
one core operation. The [guest trials](first-pixel.md) measure compositor
samples. Neither establishes physical 120 or 240 Hz, and the [launch
study](presentation-study.md) used a list app. The [minimal guest launches](desktop-responsiveness.md#idle-startup-and-keyboard)
missed 100 ms on earlier builds. Repeat on current builds after the
[catalogue changes](catalogue-cost.md). Report idle frames separately from wakeups.
Keep a blocked producer in one window while exercising the other, and
check native text composition, accessibility actions and focus through
reload. Existing keyboard, scroll and [two-window](window-attribution.md)
results cover only parts of this contract.

## One session across the three tracks

Both [GPUI](save-gpui.md) and [Rune](save-rune.md) now exercise the
shipped DevTools editor in a temporary project. After a trusted host pick,
the client explains Save and previews an approved hint change. Typing
invalidates strict undo. Recovery restores the original hint, keeps the
draft and leaves the editor ready for a native save shortcut. The tests
check the actual file bytes. Only the person operating the editor has
write authority in this scenario.

- [DevTools Save](save-action.md) uses one typed Luau declaration for its
  button and shortcut. A regression showed that a dirty flag can be right
  while an editor is given the wrong text. A late save reply now advances
  the disk baseline without replacing newer input. [Both hosts](source-files.md)
  now queue reads and writes on an ordered worker. Rune requires explicit
  opt-in for one project. Request tickets distinguish visits to the same
  path and prevent a late reply from clearing another save.
- [The private stream](save-session.md) exercises discovery, observation,
  denied invocation, worker preview, recovery and release. The native tests
  use the direct client. With explicit action access, a client can ask
  for the picked owner's catalog without knowing its name. The stream
  test finds Save by its declared effects. The host still grants access
  and supplies the approved edit for live application.
- [Paired measurements](save-action.md#cost-of-editing-inspection-and-preview)
  on 64 KiB show median host preview work of 0.8443 ms with worker replay
  versus 1.1882 ms directly. Synchronous recovery preview took 1.2904 ms.
  The following Inbox results measure a different workload.
- [Window actions](window-actions.md) operate on the picked instance.
  The [process comparison](../scripts/explorer/window_session.py) checks
  the same Inbox in Rune and the headless client. Both agree on the
  catalog, selected item, declaration and unknowns. GPUI and Rune tests
  exercise dispatch after scrolling. The one watch coalesces changes.
  Clients check for outside input explicitly.
- [Worker replay](window-worker.md) moves the baseline check for an
  initial stream preview to the existing I/O worker. At 128 built rows,
  median host work fell from 7.499 to 4.356 ms. Median elapsed time rose
  to 7.761 ms. Including selection and capture put 50 of 64 host totals
  over 8.33 ms. The two host steps can span frames. Counting missed
  frames requires presentation measurements.

In [sixteen alternating pairs per host](source-files.md#what-changed-in-time),
attaching WindowAgent changed median paired key-to-first-dirty-frame
time by +33.5 µs in GPUI and −4 µs in Rune. These are warm-process
headless trials. The [guest screen recordings](inspection-latency.md)
cover Explorer and lack an inspection control.

## Review, write and observe

The three experiments below exercise separate permissions. They do
not grant a peer the ability to write the user's source.

- **Review.** A [second process](review-session.md) chose a semibold
  hint without receiving an action ID or source text up front. Only
  the host saw the diff. The host checked approval against the current
  draw and exact source, then exported a patch without touching the
  module. An exported diff by itself loses the exact source guard.
  In [15 disposable trials](review-session.md#follow-the-receipt-to-the-tree),
  the host consumed the in-memory approval and distinguished publication,
  conflict and replacement by another writer. Only the first showed
  the approved style in the next semantic tree.
- **Write.** The [worker](source-files.md#what-happened-after-closing-the-editor)
  distinguishes a skipped save from a completed write after close.
  Both [GPUI](reload-gpui.md) and [Rune](reload-rune.md) observed the
  first changed headless frame after native Save and a real filesystem
  event. A failed rename left a retryable draft. A second writer can
  replace the file before reload, so a successful save alone cannot
  explain what eventually appeared.
  [Shell-only reload](incremental-reload.md) now reuses the catalogue.
  In paired release measurements this cut core work from 65.521 to
  0.233 ms. In separate unoptimized Save tests, the median time to a
  changed headless frame fell from 400.937 to 226.616 ms in
  [GPUI](incremental-gpui.md) and from 201.051 to 15.949 ms in
  [Rune](incremental-rune.md). Compare within each harness only.
- **Observe.** The [screen experiment](presentation-study.md) measures
  fresh launches, idle wakeups and clicks in a 10,000-row virtual list.
  All 16 release processes and 96 transitions completed in the isolated
  macOS guest. Granting inspection changed paired warm click medians
  by −0.303 ms in GPUI and −0.140 ms in Rune. Neither direction was
  consistent. This measured an available grant with no active queries.
  The color threshold includes transitions and cannot establish when
  the first pixel changed. The [follow-up](first-pixel.md) observed
  the first change at a warm median of 28.288 ms on Rune and 40.921 ms
  on GPUI. Disabling Rune's color spring in an isolated build advanced
  the threshold by 155.310 ms with little effect on first response.

## Seven questions for a running app

These are the [original user outcomes](semantic-runtime.md#architecture-and-the-questions-it-must-answer).
The [seven implementation recommendations](#seven-recommendations-revisited)
below are the means of achieving them. A working example answers a narrower
question than a feature available to any application.

| Question | Strongest evidence today | What still needs proof |
| --- | --- | --- |
| What is displayed? | The [shared view tree](../crates/moonframe-core/src/view_access.rs) describes built controls and list coverage. | A clipped label can remain in the tree. Join actual visibility and bounds to a host frame and owner revision. |
| Why? | [Explanation](live-explain.md) gives the draw cause, reads and declared classes. Files and Inbox declare selection reasons. Save declares availability. | Connect predicates to contributing inputs, the winning style rule and layout constraints. |
| What can I do? | [Scoped actions](live-actions.md) expose identity, selection, disabled state and click support. | Use one typed declaration across controls, shortcuts, menus, accessibility and clients. |
| What will happen? | Save declares possible effects. A temporary workspace verifies the write and reload separately. | Describe potential effects before dispatch, intercept them in isolation and observe completion separately. |
| What changed? | Watches report selection changes. Revisions invalidate old commands. | Follow an input through the update, state change and resulting frame. A recent message alone proves no causal relationship. |
| How can I change it? | [Explorer](vision.md) changes a live threshold. [Studio](live-studio.md) reviews structural edits on generated rows. Both support fresh undo. | [Relay](relay-integrated.md) previews a shared component in a staged project. Verify conflict recovery in a persistent project. |
| How do I prove it? | [Portable replay](seven-4.md) verifies 16 palette cases after process exit with approved fixtures. A scoped client checks the [loaded revision](review-outcomes.md) on both hosts. | Replay longer input sequences and verify the requested visible change, native accessibility and time to presentation. |

## Cross-check on 15 December

These earlier observations preceded the native review and reload studies.

I rebuilt the [headless client example](../crates/moonframe-docs/examples/actions.rs)
and [Rune window example](../crates/moonframe-app/examples/window_agent.rs).
The same core revision can identify a draw for actions and capture. The
clients expose different parts of that model.

- In `just actions --inspect --operate --capture`, querying, capturing,
  subscribing and invoking `explorer.open` for `/sample/readme.md` produced
  the [recorded before and after explanations](../scripts/explorer/raw/live/inspection.json).
  Selection changed and the previous revision was rejected. Replaying
  the earlier capture still matched its own draw. The default session
  refused inspection and invocation. That earlier capture predates
  [declared predicates](selection-reasons.md). Keep it as the baseline
  for the new replies above.
- In the Rune [process test](../scripts/explorer/window_session.py),
  the read grant offered describe, status, verify and release. Presentation
  added preview, apply, undo, preview_recovery and recover. Neither grant
  exposed action discovery or explanation. GPUI uses the same
  [session handler](../crates/moonframe-providers/src/window_agent.rs#L115).
  Separate action and inspection grants now expose the core operations.
- Running the same Inbox sources headlessly uncovered a separate failure.
  These requests reproduce the original test with the feature gate intact.

```sh
just actions --inspect --operate --capture --app crates/moonframe-app/examples/window_agent --owner inbox
```

```json
{"method":"query","owner":"inbox","action":"inbox.open","id":"2"}
{"method":"revision","owner":"inbox"}
```

Before the fix, the query returned `stale` and the revision request returned `broken`.
The [loader](../crates/moonframe-core/src/workspace.rs#L347) starts with
empty capabilities. The [list](../app/components/conversation-list.luau)
requires messaging. I copied the app and list into a temporary root.
The marked copy reproduced both errors. Changing only the feature comment
in the copy let query, capture, subscribe, invoke, explain and replay run.
Selection changed from false to true and the old draw replayed with
`matches=true, current=false`. The real feature gate remains intact.
The [headless host](../crates/moonframe-docs/examples/actions.rs#L27)
now sets messaging at startup and advertises supported components through
`describe.component_features`. A request cannot enable a feature.
The query and revision now succeed with the original source.

## Try it

- Run `cargo run --locked -p moonframe-docs --example review_hint -- ./hint.patch`
  to [review a proposed edit](review-session.md) from a fresh process.
- Run `MOONFRAME_INBOX_ACTIONS=operate,inspect MOONFRAME_INBOX_EDIT=presentation just window-agent rune`
  to use both grants together, or follow the [automated comparison](../scripts/explorer/README.md#live-development).
- Run `just window-agent gpui` or `just window-agent rune`. Pick a conversation
  and [verify the draw](window-agent.md) from a private read-only session.
- Run `MOONFRAME_INBOX_EDIT=reversible just window-agent rune` to
  [try an authorized change](window-edits.md) without editing a file.
- Run `MOONFRAME_INBOX_EDIT=presentation just window-agent rune` to
  [recover after a new selection](window-edits.md#try-the-presentation-and-recovery-grants).
- Run `just actions --capture --app examples/portable/app --owner shell --input focus --input focus-native --once`
  to check the timer’s actual startup draw without a custom fixture.
- Run `just actions --inspect --operate`. Send one JSON object per line.
  Start with `{"method":"describe"}`. The process opens an isolated app
  with real Explorer, editor and layout modules over a synthetic directory.
  Omit either grant to exercise the permission boundary.
- Run `just live-edit` for the [two reversible edits](../scripts/explorer/raw/live/two-components.json).
  Both run in temporary workspaces. Neither changes a user's files.
- Run `just authoring` for paired timings, or `just authoring named` and
  `just authoring explicit` to read the two programs.

In a single [session](live-actions.md), query `explorer.open` on
`/sample/readme.md` with owner `explorer`. Use its revision to subscribe,
explain and invoke. Use the change notification's new revision to explain
again. [Recorded output](../scripts/explorer/raw/live/inspection.json)
shows selection turning on, the addition of the `tree-selected` class and
a successful draw after message delivery. Reusing the first revision failed.
This records the owner's work. It cannot prove which statement caused the
highlight. Invoking open here requests a tab and runs no external editor.

## Seven recommendations revisited

1. **Semantic representation.** The shared tree covers roles, accessible
   names, actions and virtual-list coverage. Owner and instance IDs distinguish
   controls with the same ID. The public catalog omits the raw click payload.
   [Picked source verification](../crates/moonframe-core/src/workspace/capture/edit/picked.rs)
   connects one instance to loaded code. The [Rune](guard-visibility.md)
   and [GPUI](guard-visibility-gpui.md) tests join one renderer stamp to
   the guarded action, its clipping and the generated accessibility tree.
   Making that join available on demand and checking OS presentation remain open.
2. **Identity and actions.** [Scoped dispatch](live-actions.md) checks the
   host grant, owner, target, availability and current draw. A remount expires
   its subscription. An unchanged draw can invalidate a token without
   notifying. Query again before invoking. Only built local clicks are
   supported. [Save](save-action.md) shares a typed target and availability
   check across button and shortcut. Parameter schemas, menu integration
   and observed completion for arbitrary effects remain open.
3. **Causal inspection.** [Explain](live-explain.md) distinguishes observations,
   declarations and unknowns. It handles reads, traces, errors and missing or
   ambiguous rows. Save identifies its declaration and reason. [Files
   and Inbox](selection-reasons.md) explain which selection rule ran.
   The palette identifies where a disabled reason is drawn. A source line
   alone cannot tell us which input failed the guard. A [named argument](explain-inputs.md)
   now shows the actual boolean bound to a guard with separate host approval.
   Which inputs determined the result, winning style and measured allocation
   still need evidence.
   Keep private inputs unknown. A draw also needs a presentation signal.
4. **Isolation.** [Explorer](live-development.md) and [two inboxes](live-conversation.md)
   now share a driver. It replays the candidate on captured live inputs,
   checks the source before replacement and attempts undo even after a bad
   live draw. The draft text disappears while each inbox keeps its selection.
   On both hosts an embedder can arm a one-use Inspect Element capture
   for a specific owner. [Recovery](window-recovery.md) handles newer
   draws within a single load. A [receipt](seven-4.md) verified 16 palette
   draws after exit with separately authorized inputs. General portable
   replay still needs data adapters, clocks and concurrent source handling.
5. **Self-describing CLI.** The persistent example now supports discovery,
   query, watch, unwatch, dispatch, explanation, capture, replay and release. Watches are
   host-driven and bounded. There is no listener, background polling or
   code supplied over the request stream. GPUI's provider adapter has discovery and
   invocation. [Running windows](window-agent.md) now support a narrower
   protocol for one picked owner on both hosts. The host can allow
   [isolated preview and reversible edits](window-edits.md), grant
   [scoped dispatch](window-actions.md) and allow redacted explanation
   independently. A single watch reports changes on invoke or request.
   [Proposals](reviewed-edits.md) have their own grant and a separate
   host-only review channel. The [outcome](review-outcomes.md) is bound
   to one connection, proposal and revision. The [site offer](authorized-edits.md)
   describes a label or weight through public choice keys. With
   [public intent](site-intent.md), the host confirms which authorized
   choice loaded on the current revision. The host remains responsible
   for reviewing its public descriptions. A common application interface
   remains open.
6. **Push Luau.** The opt-in helper below connects one semantic target
   to its local update message. Typed actions, selection predicates and
   reason tags give the inspector facts to report. [Tabs](#transfer-check-on-16-december)
   use the same action API. Explicit bindings and external
   effect completion still need evidence.
7. **Language decision.** Stay with Luau. Independent pairs completed
   [Files](files-attempts.md), [Inbox](inbox-attempts.md), the
   [palette](seven-7.md#independent-submissions) and [tabs](#independent-tab-submissions).
   The [six more pairs](owner-trials.md) complete the task list with
   prepared owners. The [matched task study](semantic-runtime.md#the-explorer-experiment)
   still lacks exact tokens, allocation data, independent human review
   and repeat authors per condition. The current evidence supports
   improving Luau tooling and keeping the existing syntax.

### Transfer check on 16 December

At `6df26c21` I ran the same headless client against two unmodified demos.
Both returned `captured: true`, then `current: true` and `matches: true`.
This checks reproduction of the built view. It says nothing about which
controls the author chose to expose or which pixels reached the display.

| Demo and queried owner | Public actions and observed behavior |
| --- | --- |
| [Palette](../app/components/demos/command-palette.luau), `shell/command-palette#demo` | Two `demo.choose` targets. Theme was enabled. Reload returned `disabled` on invoke. Explanation reported the display site and left availability inputs, winning style, allocated bounds, presentation and effect outcome unknown. |
| [Tabs](../app/components/demos/tabs.luau), `shell` | Both the catalog and projection returned `actions: []`. Four keyed tabs use ordinary [click messages](../app/components/tabs.luau#L236). Keep them private until the author opts in. |

To reproduce the baseline, use the demos and library at `6df26c21`.
Copy each demo alone to a separate temporary directory as
`main.luau`. Run `just actions --app DIR --owner OWNER --inspect --operate --capture`
from the repository root. Send `{"method":"actions","owner":"OWNER"}`
with the owner above. Reuse its returned revision in
`{"method":"projection","owner":"OWNER","revision":"REV"}`, then change
the method to `capture` and `replay` in turn. For the palette, add
`"action":"demo.choose","id":"reload"` and try `explain` then `invoke`.

### Independent tab submissions

The [updated demo](tab-actions.md) deliberately exposes four close targets.
The selected pinned tab stays in the catalog with reason `unavailable`.
The other three accept a local close. General clients can see whether
closing is allowed. The pin stays private unless
the [host grants the named input](explain-inputs.md) for that target.

Two fresh sessions received the same [task](../scripts/explorer/authoring/tabs/task.md)
in separate directories. We randomized the starter assignment, gave each
four minutes and froze both submissions before running either checker.
Isolation was by instruction. The [record](../scripts/explorer/raw/authoring/tabs-attempts-v1.json)
includes support files, exact starters and submissions, notes, diffs,
timestamps and checker output. Times include launch and observation of
idle, reported in whole seconds. Both sessions reported 27 seconds of work.
Exact context and edit token counts and human scores are unavailable.

| Update style | Bytes before → after | Elapsed | First attempt |
| --- | ---: | ---: | --- |
| Ordinary ID match | 4,031 → 4,115 | 28 s | Passed, no diagnostics |
| Declaration match | 4,048 → 4,132 | 29 s | Passed, no diagnostics |

Both authors made the same substantive change. They used one guard for
availability and rechecked the current pin before removal. Each kept the
starter's ID matching style. Both knew the task, had the same public
declarations and worked without running the checker. This demonstrates
transfer of the guard. One attempt per style cannot rank authoring speed
or tell us how hard it is to discover the edit site in a running app.

## Measuring the Luau helper

```luau
ui.action("document.save", "draft", ui.button { label = "Save" })
```

The [prelude](../crates/moonframe-core/src/prelude.luau) clones the plain
control so a memoized element remains reusable. It attaches a frozen
`{action, id}` as both public target and local message. The host still
validates the declaration. Keep private data out of IDs. Use the explicit
form when the message needs different fields or a destination. A conflicting
click or unsupported element is rejected at runtime. Luau's `Element` type
does not distinguish a button from a text node.

The [release experiment](../crates/moonframe-docs/examples/authoring.rs)
generates ten controls representing the ten planned tasks. Each explicit
control declares the target once and references it as `msg` and `semantic`.
The first paired test passed. It compared the public trees, including names,
then checked every delivered message, explanation availability and absence
of external effects. Both programs passed strict Luau analysis. A numeric
ID initially passed in a scratch folder without the app's strict settings.
With `--!strict`, the checker reported the expected string versus number
error. Use strict mode when reproducing outside the app.

One Apple M4 Max, release builds, three warmup pairs, then 50 alternating
pairs. Each invocation total sums ten timed calls including target validation,
dispatch and view updates. Initial discovery, checking effects and explaining
are outside the timer. Reload includes reading the tiny temporary workspace,
with warm caches. Values below are nearest-rank p50 / p95 in microseconds.

| Program | Bytes | Reload | Ten invocations |
| --- | ---: | ---: | ---: |
| [Earlier runtime, explicit](../scripts/explorer/raw/authoring/before.json) | 1,716 | 184 / 338 | 432 / 496 |
| [Current runtime, explicit](../scripts/explorer/raw/authoring/after.json) | 1,716 | 178 / 376 | 425 / 481 |
| Current runtime, helper | 1,216 | 179 / 309 | 473 / 536 |

The earlier runtime was a temporary archive of `18b130c5` with the same
harness and `source(false)` for both arms. Only the explicit arm is shown.
The builds ran back to back. In the current build the helper saved 500
source bytes (29%) and cost 48 microseconds more per ten invocations (11%).
This is a convenience for authors. Keep fast list paths explicit until
measured. An [initial trial](../scripts/explorer/raw/authoring/proxy-clone.json)
used the proxy-aware clone on ordinary controls. A
[second trial](../scripts/explorer/raw/authoring/direct-clone.json) kept
the native clone private to the prelude after checking for an ordinary
table. The paired median gap fell from 71 to 47 microseconds. These are
small samples and do not establish an application-wide speed difference.

## Performance and next decision

Earlier [view work](view-cost.md) cut paired full-update medians from
6.478 to 4.190 ms. The original 96% included conversion as well as Luau.
[Scroll work](rune-scroll.md) removed eight missed edge clicks in a specific
28-click trace, at a cost. The [Finder comparison](semantic-runtime.md#finder-comparison-december-14-2026)
measured warm folder expansion in a VM. It did not demonstrate general
parity. The [upstream experiments](../scripts/explorer/upstream/README.md)
remain proposals.

In the [wrapping study](live-width-next.md), wrapping nearly halved
the time for two forced debug frames, but Rune did not consistently
hide the label and both inspection trees kept the clipped text.
The [follow-up](width-first-draw.md) passes a known pane width from
the parent to the mounted mod and keeps the trailing cell stable.
Both hosts then agree on the first draw. This option requires a parent
that already knows the allocation. A pane measured after layout can
still use its preceding width for one draw.

**State recovery.** [Live edits](window-edits.md) now include opt-in
[spacing and text styling](window-presentation.md). Strict undo preserves
the original VM while its draw is current. After new input, a separate
[recovery preview](window-recovery.md) can restore the original source
using the latest serialized state. GPUI retained keyboard updates and
Rune retained typed text. Both restored scrolled row geometry. An
intervening reload or remount rejects recovery.

The [large owner study](window-large.md) exposed the cost of building
10,000 records in each fresh Luau VM. In the [paired follow-up](window-indexed.md),
creating records on demand cut median selection plus preview from 7.657
to 1.726 ms for 16 built rows. At 128 built rows the median was still
12.001 ms, and all 64 indexed samples exceeded 8.33 ms. This measured
synchronous work in the fixture, excluding layout and display.

## Renderer and runtime experiments

The [current acceptance test](#acceptance-test-for-the-next-three-tracks)
supersedes the investigation list below. The following experiments
record how the priorities changed after `3315d225`.

1. [Startup stages](startup-phases.md) separate process entry, workspace
   loading, window setup and the first visible marker. Rune now uses
   the same deferred demo path as GPUI. The [gallery test](../crates/moonframe-rune/src/tests.rs#L405)
   failed on the eager path. The [job card](../crates/moonframe-rune/src/tests/command_palette/journey.rs#L457)
   keeps the gallery closed across both watcher reloads, then opens the
   demo successfully. Headless checks still evaluate demos.
   First marker improved by 268 ms in the median paired launch.
   The [shared catalogue](catalogue-cost.md) now evaluates large collections
   of components in parallel while keeping each Luau state isolated.
   In [40 guest launches](launch-memory.md), the combined builds showed
   the marker earlier by 347 ms on GPUI and 546 ms on Rune at the paired
   median. Rune took 67.5 ms longer from the immediate click to first
   change. The [delayed control](startup-dispatch.md) then found no
   consistent benefit from waiting a second. [AppKit receipts](event-delivery.md)
   split the longest clicks at native mouse-down. In a busy guest the
   longest Rune click spent 872 ms before that boundary, while the longest
   GPUI click spent 1,166 ms after shell dispatch. In the [quieter run](frame-delivery.md)
   neither tail recurred. The first changed sample arrived 11.9–13.8 ms
   ahead of its guest display timestamp in all 24 launches. Each sample
   now has a callback identity. The [Metal trace](frame-submit.md)
   links all 12 tagged changes back to their command buffers.
   Shell dispatch to commit took at most 0.790 ms. The [input trace](input-route.md)
   found GPUI already dispatching during mouse-up, while Rune dispatched
   after the event returned. Withholding a display tick came too late to
   affect dispatch in five of six main trials. [Eight more blocks](input-pacing.md)
   found dispatch after the next forwarded tick in all seven cases with
   a submission less than 25 ms old, and before it in 25 older cases
   across Rune trace and single-skip. A [tagged restart study](input-restart.md)
   reproduced the stopped-link path in all six short Rune controls.
   In the five eligible pairs the diagnostic moved dispatch 23.21 ms
   earlier but spaced consecutive commits only 9.02–15.84 ms apart.
   Keep the existing cap. The [ordered press candidate](input-drain.md)
   advances a lone primary press on a resting runtime and keeps drawing
   behind the opportunity check. In [matched guest windows](drain-window.md)
   all six short candidate clicks took that path. Median paired dispatch
   advanced 20.91 ms but the changed capture moved only 0.98 ms earlier
   with mixed signs. A [background search](drain-async.md)
   used the head start. Ranking finished a median 28.03 ms sooner across
   six short pairs, with no consistent benefit on long holds.
   [Repeated input](drain-stream.md) preserved order on 192 clicks
   and both arms went idle. Dispatch advanced 2.59 ms but worker finish
   slipped 9.77 ms by the paired medians. Keep the candidate experimental.
   [Controlled service](drain-control.md) separated the wait behind
   previous requests from worker time. Across 384 clicks and 777 observed
   moves, the longer service target gave a 5.71 ms paired completion
   advance with just 0.71 ms earlier dispatch. [Drag and timer tests](drag-order.md)
   preserved the callback order. [Queue snapshots](drain-identity.md)
   identified an independently timed hover after the press in 17 cases.
   Keep mixed queues together. [Fixed arrivals](drain-arrival.md)
   exposed earlier first sends even without early dispatch. The
   [serial replay](serial-service.md) attributes about 29 ms to earlier
   jobs overrunning the long target by the ends of bursts on both
   builds. Isolate launch order and the first send before a scheduling
   change. Preserve raw diagnostics across simultaneous writers.
   On repeat
   [background reloads](catalogue-watch.md), worker preparation shortened
   the window's part of a full reload to about 8 ms but added about 7 ms
   overall. [Verification stages](catalogue-recheck.md) now measure
   registration separately. We kept the original directory scan after
   two series found no median improvement in apply time.
   Preserve the same-size replacement test when moving the remaining file
   reads off the window thread.
2. [Verified intent](intent-client.md) worked with the same two opaque
   keys assigned in either direction. Missing descriptions prevented a
   proposal. An intervening update prevented verification. In six
   [Tally test processes](live-review.md), refusal, apply and fresh undo
   preserved the current search text on both renderers. This required
   extracting one inline row in a temporary copy. The [Cairn journey](mounted-review.md)
   instead uses an existing mounted control. Each of twelve reloads
   preserved the query and closed the palette. Both hosts stopped when
   the decision was missing. [Worker replay](worker-review.md) now binds
   background results to the original review. All six stale decisions
   failed after new input. [Cairn's Luau initializer](palette-lifecycle.md)
   keeps the palette open on live reload and closed on a restored launch.
   The [interactive console](interactive-review.md) now takes explicit
   decisions on a separate terminal thread. In [two guest windows](desktop-review.md)
   OS typing continued through refusal, a stale approval, apply and fresh undo.
   The [second app](second-review.md) uses the same review controller in
   Inbox. The slowest host capture took 650.3 µs in 64 small debug previews.
   On [both desktops](inbox-desktop.md) the draft line changed while
   selection stayed on another row. Returning to the same selection
   after undo restored every sampled pixel.
   The operators were scripts. The [larger experiment](review-scale.md)
   kept stale refusal, approval and fresh undo across four consumers.
   Sharing the private tree reduced median job preparation to 1.24 ms
   on GPUI and 1.29 ms on Rune in the alternating repeat. Collection alone
   still took 19–20 ms. [Counting fixed fields directly](capture-budget.md)
   preserves the 4 MiB limit and brings median capture to 9.22 ms on
   GPUI and 9.73 ms on Rune. Four of six previews per host still exceeded
   8.33 ms in debug. All 24 [release captures](capture-release.md)
   fit that reference, including both baselines. The new guard cost
   140 µs against 135 µs for the first copy of a 96-row tree. Worker
   replay accounted for about 93% of the remaining wait on both hosts.
   [Separating the worker stages](replay-stages.md) put the original
   and proposed draws near 15 ms each, with another 1.08 ms in the
   predicate including disposal of the original. One helper brought
   the median preview reply from 34.16 to 21.62 ms in the shared harness.
   Keep the helper experimental until both hosts repeat the result
   under concurrent load with an explicit memory budget. The [checked
   reader](reader-replay.md) now traverses ordinary tables in one
   callback pass. The initial run showed no reply gain. A separate
   repeat met the predeclared rule with 20 of 24 paired process wins
   and 4.36% lower median paired replay time. The [live comparison](reader-hosts.md)
   won only four of eight GPUI pairs and five of eight Rune pairs.
   [Reading the same value twice](reader-paired.md) isolated a 7.60%
   median warm traversal saving across 32 processes. The effect survived
   reversing the order. [One traversal per live draw](reader-alternate.md)
   saved a paired median 245 µs on GPUI and 203 µs on Rune. Keep the
   faster reader. [Stage clocks](reader-display.md) reproduced the read
   saving on both hosts. [Scheduled clicks](reader-offset.md) changed
   the sign of the observed latency difference on each. [Drawable tags](reader-submit.md)
   now link all 432 clicks to submission. Presentation times were zero.
   [Turning off Rune springs](reader-motion.md) cut final submissions
   from 83 to 8 across four windows at speed zero. [Two wakes](rune-wakes.md)
   submitted identical images. [Skipping the second main wake](notify.md)
   cut final submissions from eight to four and intervening submissions
   from 189 to 92 on a fresh run. In [complete intervals](notify-repeat.md)
   submissions fell from three to two per click with motion off.
   [Two live windows](notify-peers.md) kept all 72 expected color updates.
   [Detached hardware controls](reader-hardware.md)
   supplied real deadlines but no positive presentation times. Measure a
   visible window on dedicated hardware before claiming a latency gain.
   Test whether people can tell which instances an approval affects.
3. [Guard visibility](guard-visibility.md) connects the named argument
   and the renderer's clipped area to the accessible node on Rune. The
   accessibility bounds can be wider than the region a pointer can hit.
   [GPUI](guard-visibility-gpui.md) now honors the requested button size.
   Both hosts allocate 160 points and clip to 82. In the [macOS probe](os-guard.md),
   AX hit testing still found the button at x = 121. Pointer delivery
   respected the clip. [Candidate patches](native-boundaries.md) now pass
   the AccessKit consumer tests on both hosts, including the Rune label
   just outside the clip. [macOS](native-validation.md) now reports
   the visible 82 points on both patched builds. Hits at 81 still reach
   the target, hits at 83 and 121 miss it. The dependency pins are unchanged.
   [Scrolling and transforms](native-geometry.md) exposed a separate
   GPUI fallback click delivered to a neighbor. The revised patch fixed
   the target. Rune needed a consumer clip and local transforms to match
   its pointer grid. In the [VoiceOver trial](native-voice.md), both
   patched builds reached the right visible control. Rune still activated
   a fully hidden row after a scroll. The [press candidates](visible-press.md)
   now suppress that activation. Rune reveals the target and requires
   another press. GPUI keeps the scroll position. Direct AX checks
   followed the keyed row on reorder and rejected a stale handle after
   removal and key reuse. [Listener tests](listener-press.md) found
   hidden links could still fire on GPUI. The revised candidate checks
   visibility and eligibility before both dispatch paths. That candidate
   failed all eight [custom control checks](custom-press.md). The new
   version waits until the hooks finish and treats synthetic children
   as listener-only. It passed 20 headless cases, then redirected
   [presses on overlapping controls](overlap-press.md). Binding callbacks
   to the requested control passed all 25 main cases and the macOS
   guest sequence. In the [focus follow-up](press-focus.md) the next
   character reached the draft in four more cases. Explicit requests
   still focused even a disabled control. The [native comparison](focus-policy.md)
   separates focus policy from activation. A held press survived
   disabling and re-enabling the pinned button. [A real Luau button](button-interrupt.md)
   reproduced both stale activations in a macOS guest. The independent
   GPUI fix canceled the held mouse and Space gestures and kept fresh
   presses working. Removing just one handler exposed another stale action.
   [The revised GPUI patch](gesture-bindings.md) passed 46 headless
   sequences. In [live Luau windows](binding-window.md) the revision
   canceled all four stale actions and kept subsequent presses working.
   The [dense list](binding-cost.md) showed no consistent extra redraw
   cost in 24 process pairs. The [upstream suite](binding-suite.md) exposed
   a mixed-key regression. The corrected GPUI patch passed all 635 active
   upstream tests alone and with overlap-press. The [corrected guest trial](binding-verified.md)
   preserved mixed-key activation across continuous bindings, canceled
   stale presses and showed no consistent redraw cost across build orders.
   Check partially covered controls and late transforms on a physical Mac with a
   VoiceOver user before proposing a common reveal policy. In four
   instrumented conversions on the patched builds the first Return kept
   marked text, the second cleared it and only a later US Return submitted.
   Keep failed conversions distinct from submissions during composition.
4. [First-click traces](first-click.md) show that the time to the
   final color mixes the first response with deliberate animation.
   [Explicit instant feedback](instant-feedback.md) now works for Rune
   fills. In [eight guest blocks](motion-route.md) the Luau declaration
   removed a median 432 ms between first change and final color on Rune.
   Both GPUI styles were already exact on the first changed sample.
   In the [three-row control](sibling-motion.md) all 12 instant fills
   reached the final color on first change, and 11 launches showed an
   intermediate color on a neighbor. Keep normal motion by default.
   Verify the same interaction in a shipped app with text and icons.

### Earlier baseline

The three experiments starting at `6df26c21` established the following
boundaries. Keep the [original seven criteria](#seven-recommendations-revisited)
when deciding whether to expand the API.

1. **Verify a reviewed change.** The [receipt](review-outcomes.md) distinguishes
   a denial, conflict, supersession, write, load failure and verified load.
   Private approvals remain with the host. In five debug observations, preparing
   the host snapshot took 0.491–1.134 ms. Worker replay and comparison took
   6.291–12.540 ms, and approval checks took 0.121–0.270 ms. The test driver
   waits for the worker. Measure a real application resuming on completion
   before claiming a frame-time improvement.
2. **Transfer the design.** The [paired tab task](#independent-tab-submissions)
   exercised the same typed actions without adding a tab-specific protocol.
   The owner rechecks the current pin on every close. A public explanation
   at that point could not identify the input. The [next round](explain-inputs.md)
   added an authorized guard argument. Native testing found
   that Rune skipped shortcuts on focused stacks. The [adapter fix](tab-actions.md#renderer-routing-on-16-december)
   now exercises the same demo on both renderers.
3. **Protect desktop responsiveness.** The [release campaign](desktop-responsiveness.md)
   measured 288 clicks and 12 minimal process launches on pinned builds.
   While the provider was blocked and inspection active, median time to first
   guest color change was 41.121 ms for GPUI and 31.923 ms for Rune. Minimal
   fresh-process medians of 431 and 533 ms missed the 100 ms goal in this VM.
   Both accepted dead-key composition. The OS probe could not identify the
   disabled button on either host. The [repeat scan](native-acceptance.md)
   found both buttons and exposed a Rune role bug, now fixed. Full IME,
   GPUI idle submissions and sustained 120 Hz remain open. In the
   [two-window experiment](desktop-peer.md) every one of the 24 foreground
   clicks with a blocked peer completed before the provider was released.
   All four blocked peers acknowledged the update, though the covered
   window sample still showed its previous color after 700 ms. In a
   [fresh reveal test](desktop-reveal.md) both hosts showed completion
   in both display samples after raising that same window. The first
   visible frame and recovery latency remain unknown.

**Acceptance test.** Give an independent author a user pick and
a description of a change, then withhold the prepared project, component
name, command ID and edit site. Record corrections, time, missing context
and interventions. Keep the [scripted journey](#one-session-from-a-click-through-undo)
as a control. Preserve Luau and both hosts.

Keep the following full acceptance criteria for the demonstration.

1. **Operate and explain.** Have a single Luau declaration drive the
   palette row, Return key and semantic invocation. Use the same guard
   after filtering, reorder and a change of focus. Verify a disabled
   command never runs, a permitted one reaches its parent once, and
   private commands stay private. Include a native accessibility check.
   Report the rule, inputs, source and measured visibility for the same
   draw, or identify exactly what is unknown. Repeat animated hit checks
   with clipping and time inspector resolution separately from presentation.
2. **Reproduce and review.** Replay the picked component in a second
   process after the first exits. Require a redacted, versioned capture
   with intercepted effects. Check two widths, themes and locales.
   Separately, on a live instance, reject an outdated approval after
   another consumer changes. Exercise approved apply and fresh undo on
   GPUI and Rune. Preserve the latest query, selection and focus. Record
   dispatch, parent receipt, first changed draw and presentation separately.
3. **Measure authoring and responsiveness.** Compare independent ordinary
   and declarative Luau attempts under equal conditions. Count corrections,
   context and edit tokens, diagnostics, allocations, reload latency,
   explanation coverage and human review. Record any unavailable measures.
   Stall a producer in a second window during the interaction. Report
   input latency tails, idle work and inspection overhead with the outcome.

Count the task as an end-to-end demonstration only if a fresh client can
complete it without a prepared edit or privileged hints. Keep Files, Inbox,
palette and tabs as regression cases. The [six new pairs](owner-trials.md)
exercise settings, tables, search, dialogs, trees and editors. The editor
is a small pending-save control. Generalizing to DevTools Save and a
running application is still an open test.

### Regression cases and open experiments

The [Files submissions](files-native-review.md) connect the three tracks
for one task with two input programs. The [resize study](live-width.md#which-files-draw-did-we-inspect)
uses current selection declarations. The two submitted programs deliberately
use a pinned earlier baseline. At 239 → 240 both hosts still needed
another draw to show sizes. A disappearing Rune label was still visible
after it stopped participating in the new layout.

The [Inbox change](inbox-native-review.md) passed on both hosts.
[Discovery](component-discovery.md) now starts from the left selected
row on apply and the right on undo. The host supplies the trusted
component name and per-owner grants. The framework finds all loaded
consumers within the workspace, verifies their current draws and
checks membership again at approval.

The [shared test](../crates/moonframe/src/e2e/inbox_review.rs) now changes
the right feed during apply and the left feed during undo. Only the peer
revision changes. All eight stale approvals failed across [GPUI](../scripts/explorer/raw/live/inbox-peer-gpui-v1.txt)
and [Rune](../scripts/explorer/raw/live/inbox-peer-rune-v1.txt), two authored
solutions and two directions. Each fresh review then succeeded. Undo
restored the newer draft. Run the `inbox::review::` library tests on both
hosts with `--nocapture --test-threads=1`. The host still selects the
trusted source. Repeat the palette's source lookup on a shared Inbox row,
revealing consumers only after all required grants pass.

The [responsive layout trial](width-band.md) sends a boolean when the
parent knows the width and the component publishes its threshold.
A resize that stays in the same band reuses the Files draw on both hosts.
Flexible panes still use delayed measurement. Measure a generic approach
to that case with clipping and animation enabled.

Repeat Files with the current selection declarations. Record first and
settled observations at 239, 240 and 241. Check input revisions, winning
rules, bounds and clipping. Exercise conflicts and superseded writes
through each watcher and the [review worker](patch-commit.md).

The [single-mod prototype](module-reload.md) now has a
[guarded loader](module-watch-core.md) and
[real watcher tests](module-watch-native.md) on both hosts.
Keep the new path opt-in. Shared components still require full reload.
Before changing defaults, prove event coverage during atomic saves and
renames, test native resource ownership under partial rollback and
measure GPUI debounce separately from release-window scheduling.
Run [active queries](first-pixel.md#active-explanations-during-clicks)
during navigation and reload. Keep their costs with
the correctness results. A speedup alone cannot pass this milestone.
