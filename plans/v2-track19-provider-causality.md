# Track 19 · Provider and frame causality

Enable `workspace.trace_view(owner, true)` before input. Query the same
owner, public action and current revision through the authorized `explain`
path (WindowAgent with `with_causal_inspection()` or the shared host
bridge). Disable with `trace_view(owner, false)`. No wire request can
start tracing. Private layout offers and review permissions are unchanged.

## Reading observed.timeline

Follow a current draw's batch to updates. A provider origin with
`response = "accepted"` has a request ID linking to the outbound step.
Follow its origin back through update IDs to dispatch. The ID inside
`input.request` is a worker counter, never a join key. Operation, batch and
worker labels are local to one answer. No names, payloads, raw thread IDs
or state values enter the timeline. The last 128 steps are retained per
traced slot. A missing edge stays unknown, including after eviction.

GPUI and Rune call `Workspace::causal_frame` during element construction
and `Slot::record_frame` for converted slots. `causal_construction` returns
the last observed pass only for a retained successful draw matching the
authorized revision. Cached or spread paths can lack evidence. Dispatch
does not establish physical input. The element pass establishes neither
visibility nor scanout. GPUI's platform draw call and Rune's targeted
refresh lack a drawable presentation receipt tied to this revision.
Presentation stays unknown on both. No timer or frame callback is armed.

## Route and limits

`take_causal_outbox` snapshots retained `outbox_cause` indices before drain.
`Providers::send_causal` carries a weak handle outside provider data.
One live proof per native route can be claimed by one synchronous
`Latest::trigger().update` in receive. The revision travels with the result.
`Newest::take_causal` checks the existing cancellation and stop flags,
the exact run and completed receive, then spends the proof once.
`Accepted::apply` uses `set_host_input_from` for proven results.
GPUI caches only the input for later windows. The original APIs remain.

A newer send retires prior evidence even if ignored. Multiple jobs,
merged pending changes, replaced packets, early drains, refreshes,
restarts and unrelated windows cannot supply an inferred match. Ordinary
publications, process/Wasm messages and directed replies lack this proof.
Data delivery and equal-value suppression keep their normal behavior.
A response with no subscriber update or direct cache miss can leave no
history step.

## Headless repro

Use the warmed debug target. Run the focused suites individually.

```sh
cargo test --offline --locked -p moonframe-core --lib workspace::history::
cargo test --offline --locked -p moonframe-providers --lib -- correlation:: publication:: latest:: window_agent::actions::causal::
cargo test --offline --locked -p moonframe --lib -- e2e::tab_actions:: launch::agent::
cargo test --offline --locked -p moonframe-rune --lib -- poll::tests:: launch::agent::
cargo test --offline --locked -p moonframe-core --lib causal_route_cost -- --ignored --nocapture --test-threads=1
cargo test --offline --locked -p moonframe-providers --lib native_route_cost -- --ignored --nocapture --test-threads=1
```

The first bench alternates legacy drain and causal drain plus a pass.
The second rotates legacy, tracing off and tracing on through a real native
worker with acknowledgement barriers. Both measure within one binary.
Compare the same legacy path on the base build to quantify common-path
costs. Central execution and measurements are pending.
