# Keep the time visible in a narrow sidebar

A fresh client on GPUI and Rune requested exactly that sentence. The
[host](../crates/moonframe/src/e2e/relay_shared.rs#L388) picked an unselected
synthetic conversation by point and explicitly granted one edit. The client
knew only the request and the connection. It received a measured width of
260 pt, the current inline rule (260 ≥ 0), the offered threshold of 280 pt
and permission `none`. It sent no owner, file, row ID, source, or prompt.

[LayoutGrant::with_request](../crates/moonframe-providers/src/window_agent/proposal/layout.rs#L80)
accepts one optional public phrase from the trusted host. The
[client](../crates/moonframe-providers/src/window_agent/client.rs#L231)
matches the complete phrase locally, ignoring surrounding whitespace and
ASCII case. The numeric description remains valid and binds the loaded
receipt. Undo requires a new pick and the host's verified inverse.
No new remote methods or default grants were added.

## What was drawn

The [shared test](../crates/moonframe/src/e2e/relay_shared.rs#L825) mounted
three copies of Relay's shipped Luau sidebar in one live workspace. Each
review transferred [all checked inert views](../crates/moonframe-providers/src/window_agent/proposal/module.rs#L383)
to separate headless windows. It clicked the passive rows, checked for
outgoing messages and verified the absence of clickable accessibility
actions. A separate trusted Luau shell used [confirm](../app/components/confirm.luau)
to show the threshold change and each checked result. Both renderers
verified the title, explanation and visible pairing of every width and
placement. GPUI used Escape and Command-Enter on macOS. Rune clicked the
rendered buttons.

| Scripted decision | Observed result on both hosts |
| --- | --- |
| Reject | Denied receipt, original bytes |
| Approve after the wide peer changed from 320 to 310 and back | Pick revision unchanged, peer revision changed, stale approval refused, denied receipt |
| Approve a fresh review | 260 pt stacked, 280 and 320 pt inline |
| Approve undo after picking the same unselected row again | All inline, original bytes restored |

There were 12 candidate draws per host. For apply and undo, all six
reloaded name and time box pairs per host matched the previews relative
to the name's top edge. The static search field shifts the vertical origin.
The selected conversation never changed and no conversation was activated
in this test. The separate single-mount regression intentionally exercises
ordinary selection between edits.

**Visual gap.** These are scripted test windows. The passive views run
sequentially and the dialog shows their summaries. There is no combined
production Relay review panel or human decision here. Studio's chat names
its two example files directly, so this test uses Moonframe's general
confirmation component. Native presentation and user focus remain unverified.

## Evidence and reproduction

[GPUI](../scripts/explorer/raw/transfer-workflow/gpui-final.log) and
[Rune](../scripts/explorer/raw/transfer-workflow/rune-final.log) each passed
three tests. [Provider](../scripts/explorer/raw/transfer-workflow/provider-final.log)
passed seven, including undeclared and partial wording and incomplete
preview transfer. The original [GPUI](../scripts/explorer/raw/transfer-workflow/gpui.log)
and [Rune](../scripts/explorer/raw/transfer-workflow/rune.log) single-mount
logs supply the [replay](transfer-replay.md) revisions. Logs include synthetic
host observations. Only the public discovery and receipt fields cross
the connection.

The [Rune pilot](../scripts/explorer/raw/transfer-workflow/rune-pilot.log)
caught the old point landing on the first row after stacking. Undo now
targets y = 232 instead of 210. The [GPUI build](../scripts/explorer/raw/transfer-workflow/gpui-pilot.log)
needed a borrowed path. A [full refresh](../scripts/explorer/raw/transfer-workflow/gpui-dialog.log)
could remeasure the picked owner too. The stale test delivers the peer
update between draw and approval and asserts both revisions independently.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
cargo test --locked --offline -p moonframe-providers --lib -- window_agent::proposal::module::tests::relay::offer window_agent::client::tests --nocapture --test-threads=1
cargo test --locked --offline -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio --lib -- e2e::relay:: --nocapture --test-threads=1
cargo test --locked --offline -p moonframe-rune --lib -- tests::relay:: --nocapture --test-threads=1
```
