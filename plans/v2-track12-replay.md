# V2 Track 12 · Safe interaction replay

The first increment reproduces an ordered sequence of semantic clicks in
one fresh Luau VM. It works with an existing authorized `ComponentCapture`
for a module or a stateful component. The original `replay`,
`matches_candidate`, portable `check_sends` and edit APIs are unchanged.

## Host workflow

1. Capture the exact current owner and revision with a trusted `CaptureGrant`.
   Independently authorize operation for that owner using `ActionScope`.
2. Call `capture.prepare_interaction_replay(&ws, grant, scope, revision,
   &targets)`. Each target is a `SemanticAction` containing an action and ID.
   The first target must be a supported current click and must match any
   original action pick.
3. Move the single-use `moonframe_core::InteractionReplay` to a bounded
   worker. Call `job.run()` there to obtain a `moonframe_core::InteractionPreview`.
   Never run it or wait for its completion on the window thread.
4. On completion, call `preview.check_current(&capture, &ws, grant, scope)`
   with the current grants. Require `preview.complete()` before using the
   result as evidence in a review. Keep the original capture alive until
   this check. Recapturing the same draw cannot renew an expired preview.
5. `preview.summary()` returns an ordered version-1 `Data` report. Successful
   entries contain `ok`, `state_changed`, `view_changed` and `effects`.
   A failure contains only `ok = false` and a stable capture error code.
   That entry ends the sequence. Later clicks never run.

The report retains no control IDs, owner names, labels, paths, payloads,
state, source or Luau diagnostics. Even coarse behavioral information can
be sensitive. The host decides who may see it.

## What actually runs

The worker reconstructs the captured library, stylesheet, application
slices, plain state, props and list windows. It uses `Module::replay`,
skips init, compares the module interface, then checks the original tree,
reads, state and props before delivering anything.

Each click resolves again on the latest checked tree. Only a unique,
enabled control with a local message qualifies. Search skips closed
overlays, hidden panes and child owners. Clipboard, modifier-dependent and
nonlocal actions are unsupported. The host cannot inject a message.

`Module::update` runs with the control's actual message. All outgoing
sends are intercepted in order. Only their broad classes survive
(`provider`, `app`, `topic`, `message`). No recipient lookup, request
processing, topic publication, persistence, provider execution or other
workspace dispatch occurs, including self-sends. Effect classes describe
requests and do not establish authorization, validity or completion.

Replay checks the read set immediately after each update, before redraw
resets it. This catches new keys and iteration through an `app` table
retained by a Luau closure. The next checked draw must independently
preserve the captured read set and props.
Changing state during drawing, introducing an uncaptured input, broken
views, failed updates and budget failures stop replay. The VM is dropped,
including partial mutation from a throwing update.

The synthetic `flow.luau` fixture takes two clicks on one changing
control, enables Publish, intercepts five outgoing requests and then
reveals Finish. Its assertions require state to progress through
0 → 1 → 2 → 3 → 4. A self-send would throw if delivery occurred.

## Bounds and limits

- 1–16 clicks with at most 8 KiB of target strings in total.
- 64 KiB cumulative checked message and outgoing payload budget.
- 32 outgoing requests across the entire sequence.
- At most `MAX_VIEW_NODES` visited nodes per target lookup.
- Existing capture budgets for each state and checked tree, plus normal
  VM memory and instruction limits.

The existing module reader constructs the sends vector before the replay
budget checks it. A tighter peak allocation limit needs an incremental
send reader inside the module runtime. This increment uses trusted loaded
programs and accepts no client-supplied source.

This is an in-process simulation of local semantic clicks. It does not
record physical events, recreate upvalues, synthesize provider results,
follow child owners or promise deterministic clocks, native presentation
or cross-process reproduction. Application inputs and list windows remain
fixed. Any changed observed read set is rejected conservatively.

## Future reviewed edits

Use this job as an additional baseline in the existing review worker.
Run the same approved targets against a separately authorized candidate
initialized from the same frozen inputs. Compare the ordered outcomes and
require the worker's original capture to remain current. Retain the existing
`PatchReviewAdapter` source, consumer, revision, conflict and approval
checks. A matching replay supplies behavioral evidence and grants no
authority to install code, write files or execute previewed effects.

## Headless checks

```sh
export CARGO_BUILD_JOBS=2
export CARGO_PROFILE_TEST_DEBUG=0
export CARGO_PROFILE_DEV_DEBUG=0
cargo test --locked -p moonframe-core --lib workspace::capture::replay::sequence::
cargo test --locked -p moonframe-core --test interaction_replay
cargo test --locked -p moonframe-core --lib workspace::capture::
cargo clippy --locked -p moonframe-core --lib --tests -- -D warnings
cargo +nightly fmt -p moonframe-core -- --check
just check-file-size
just check-sorted
```
