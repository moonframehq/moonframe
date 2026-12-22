# Track 11 · Causal history in moonframe-core

## Inspector handoff

Enable `workspace.trace_view(owner, true)` **before** the interaction. This starts
a fresh trace. With the same owner, host-approved scope and current action
revision used by the inspector, call

```rust
let history = workspace.causal_history(owner, scope, revision)?;
```

The result is `Option<moonframe_core::causal::Timeline>`. Off returns `None`.
A missing owner, unauthorized namespace or stale revision returns an
`ActionError`. Disable with `trace_view(owner, false)`. Unmount drops the trace.
A successful slot reload starts a new chain. Reading history never runs a view.

Walk `steps` oldest first or start at the `Step::Draw` matching the pick's
revision. If absent, the build is unknown. Join updates by `batch` and follow
`Origin::Update(id)` or `Origin::Provider(source).request` to an earlier
update or request. `Control` means a dispatch entry. It makes no claim about
physical input. `Unknown` includes unobserved and cross-instance senders.
A build revision says nothing about presentation or which property changed.

The existing pre-view shallow comparison reports one **net** changed-key
count for the batch. Overflow counts as one bucket. Missing, failed or
incomplete comparisons stay unknown. A zero net change can hide intermediate
writes. No extra state snapshots run per message. The timeline exposes no
names, message bodies, state values, error text or provider payloads.

## Provider handoff

Before `take_outbox()`, read `workspace.outbox_cause(index)` for the exact
outgoing item. Carry that opaque token separately through the host's request
and worker dispatch. For an accepted result with proven correspondence, use
`workspace.set_host_input_from(key, value, input, &[token])`. Only one candidate
for the same provider key and a retained request in this instance can link.
The host must verify worker lifetime and dispatch identity. Never pair by
arrival order, equal counters or the last send.

Existing hosts can continue calling `set_host_input`. Subscriber deliveries and
the first versioned direct cache miss still identify their input when known.
The originating request stays unknown until the host carries the token.
Equal values retain normal cache behavior. No renderer or host wiring changed.

Each traced slot retains up to 128 steps. Eviction sets `truncated` and removes
dangling links from reports. The shared pending outbox index holds at most
128 tokens and clears on drain. Queue tracking is bounded by `MAX_SENDS`.
Only traced slots own the session. With tracing off, dispatch checks for a
session without allocating queue storage, generating IDs or sampling state.

## Headless measurements

Same Mac, unoptimized test profile, debug info off, two build jobs. Times in
µs. Shared machine load varies. These measure core work only.

| Work | Before | After |
| --- | ---: | ---: |
| Existing 64-row update, tracing off, median | 1362.91 | 1331.06 |
| Existing on-demand causal explanation, median | 406.78 | 401.02 |

The new three-update dispatch with one request and one view took **53.76 µs**
off and **64.35 µs** on (median of 11 batches of 200, +10.59 µs including
existing history and state diff). A full timeline query averaged **16.03 µs**
over 2,000 reads.

```sh
cargo test --locked -p moonframe-core --lib workspace::history::
cargo test --locked -p moonframe-core --lib -- --ignored --nocapture --test-threads=1 causal_introspection_bench workspace::history::tests::history_cost
```
