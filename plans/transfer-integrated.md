# Can a client move the time without opening the conversation?

17 December 2026, worktree based on 451d5043. The client was given
“Keep the time visible in a narrow sidebar” and a host connection.
Both hosts let the client propose the change without learning a conversation
ID. The host declared that exact request as a second name for an existing
offer. A different phrase still needs an explicit match. This tests the
protocol with a fresh client. An independent agent has yet to try it.

## Three kinds of evidence

```mermaid
flowchart TD
    P[Host picks a private row] --> O[Public width decision and wording]
    O --> C[Fresh client requests the offered edit]
    C --> V[Host checks three inert previews]
    V --> D{Scripted review}
    D -->|Reject or changed peer| X[No write]
    D -->|Approve| W[Conditional write and reload]
    W --> L[Verify all mounted rows]
    L --> R[Public receipt for this revision]
    L --> U[Fresh review for undo]
    P -. Synthetic inputs only .-> S[Rebuild in a fresh Luau process]
    S -. Compare placement .-> L
```

* [Relay review](transfer-workflow.md) ran the existing component in three
  simultaneous sidebars. Every decision had three passive previews. The
  host tested rejection, an intervening peer update, approval and undo.
  The tests drove the confirmation controls. The separate single-sidebar
  workload changed selection and search before undo.
* [Replay](transfer-replay.md) recorded twelve picks from two renderers,
  three widths and two inspection settings. The core harness reconstructed
  three cases, each in a new process. It intercepted the search effect.
  The GPUI view after reload reported a message update. Rune reported a
  module reload. A final view cause alone cannot reconstruct the event sequence.
* [Native typing](transfer-native.md) used Studio in a macOS guest. Both
  preserved drafts. Only GPUI accepted the next key directly after all
  three review decisions. Rune accepted input after another click in the
  draft. The [trial sheet](../scripts/explorer/transfer-native/trial.md)
  leaves human observations open. No physical display latency is inferred.

## Independent pixel run

The [GPUI trace](../scripts/explorer/raw/transfer-integrated/GPUI.log)
and [Rune trace](../scripts/explorer/raw/transfer-integrated/Rune.log)
repeat the single-sidebar test with pixels enabled. Inspection on and off
gave the same counts. The table shows changed pixels against each host's
own original layout, for the two-row apply and the filtered one-row undo.

| Width | GPUI apply / undo | Rune apply / undo |
| --- | ---: | ---: |
| 260 pt | 35,180 / 26,394 | 9,259 / 6,912 |
| 280 pt | 0 / 0 | 0 / 0 |
| 320 pt | 0 / 0 | 0 / 0 |

GPUI uses an offscreen replay. Rune reads the test window's rendered image.
The counts depend on the rendering path and scale. Use them for regressions
within each renderer. At 280 and 320 points the host deliberately tests
the shared change locally, since the client receives no offer there.
All twelve cases matched the earlier [visible study](visible-integrated.md)
for pick coordinates, relative row geometry and pixel counts. A repeat on
the final [GPUI](../scripts/explorer/raw/transfer-integrated/GPUI-repeat.log)
and [Rune](../scripts/explorer/raw/transfer-integrated/Rune-repeat.log)
test builds reproduced those results.

The [first GPUI](../scripts/explorer/raw/transfer-integrated/GPUI-pilot.log)
and [first Rune](../scripts/explorer/raw/transfer-integrated/Rune-pilot.log)
attempts caught a bad expectation. The explanation describes the current
comparison. Before apply the width satisfies 260 ≥ 0. Before undo the
active minimum is 280, so the same width satisfies 260 < 280.

### Repeat

From the repository root on a Mac with a headless GPU, run the
[renderer checks](relay-native.md#reproduce) with the two filters
`relay::clipped_and_stale_picks_are_rejected relay::relay_workload`
after Cargo's `--`. Keep the lines beginning with `visible_`, `relay,`,
`relay_`, `replay_`, `transfer_` or `test result:`, stripping the Rust
test name before the first record. Never overwrite the originals.

The offline [pixel check](../scripts/explorer/relay/test_transfer.py)
connects each advertised edit and its confirmation to the observed pick and
load. The [archive check](../scripts/explorer/transfer-replay/archived.py)
joins the original measurements and both pixel runs to the recorded core result.
Both run under `python3 -B scripts/explorer/benchmark_archive.py --replay`.
Re-executing Luau also requires the [trusted fixture](transfer-replay.md)
and a built example.
