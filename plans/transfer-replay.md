# Replaying the private Relay pick

17 December 2026. [Three fresh Luau processes](../scripts/explorer/raw/transfer-replay/verify.log)
reproduced the timestamp placement observed in [GPUI](../scripts/explorer/raw/transfer-workflow/gpui.log)
and [Rune](../scripts/explorer/raw/transfer-workflow/rune.log), each with inspection off and on.
All twelve [host picks](../crates/moonframe/src/e2e/relay_shared.rs#L494)
at (70, 210) resolved to stack path `[0,1,0,1]` in the synthetic sidebar.
The host checked the row without dispatching its action.

| Pane | Original minimum 0 | Inert preview and reload at 280 |
| --- | --- | --- |
| 260 pt | Inline | 260 < 280, below the name |
| 280 pt | Inline | 280 ≥ 280, inline |
| 320 pt | Inline | 320 ≥ 280, inline |

The [measurement](../crates/moonframe-core/examples/relay_replay.rs#L170)
starts with a fixed, nonshrinking pane. Before measurement, width and comparison
are unknown and the time stays inline. The floating zero-height probe spans
both edges outside the border. The reproducer takes its actual local message,
adds the recorded pane width and checks the [sidebar update](../examples/relay/mods/sidebar/main.luau#L60)
stored it in `paneWidth`. With no fixed mount prop, the [recent list](../examples/relay/mods/sidebar/main.luau#L155)
passes that measurement to the [Luau decision](../app/components/conversation-list.luau#L311).
The [check](../crates/moonframe-core/examples/relay_replay.rs#L130) compares
the declared result with the timestamp's actual parent.

The [receipt](../scripts/explorer/raw/transfer-replay/receipt.json) keeps renderer
draw numbers separate from owner revisions. Preview and load reference the picked
revision. Geometry stores name x, width and height, then time x, y relative to
the name, width and height, all in points. The passive header changes absolute y.
Both hosts reported an update at pick. At the loaded observation GPUI reported
an update and Rune reported a reload. The exact later GPUI message is unknown.

[Core replay](../crates/moonframe-core/examples/relay_replay.rs#L227) uses the
recorded width and path in a fresh synthetic workspace. It checks the grant,
replays the original, validates the threshold transition, projects the actual
candidate, reloads a temporary file and compares the entire loaded tree with
the unstripped candidate. The old hit expires. A separate search event produces
one exact outgoing request per case, intercepted before delivery. No provider
runs. [Verification](../scripts/explorer/transfer-replay/replay.py#L67) checks
revision links before comparing equivalent stages across processes.

## Reproduce offline

From a trusted checkout with cached dependencies, run the following. For an
extracted evidence bundle, point `dir` at its copy of the harness and keep
`--repo .` aimed at the built checkout. Verification needs no renderer logs.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
rail=/Applications/Sheprd.app/Contents/MacOS/sheprd
dir=scripts/explorer/transfer-replay
"$rail" chat rail run --name replay-build -- timeout 270 cargo build --locked --offline -p moonframe-core --example relay_replay
"$rail" chat rail run --name replay-verify -- timeout 270 uv run --no-config --offline --no-project python -B "$dir/replay.py" verify --repo . --pin ec23e9405574ef09106012d19f8b0b2e201458850b82502b5a95e83b76c67962
```

To issue a new receipt in the checkout, replace `verify --repo . --pin …`
with `record`. This reads both workflow logs, runs the core example and replaces
the receipt and checksum. Each recording has fresh revisions. Run
`test_replay.py` with the same Python command and no arguments in the checkout.
[All 19 checks passed](../scripts/explorer/raw/transfer-replay/tests.log),
including a separate directory with no logs or checksum file, missing inputs,
altered geometry, wrong row, stale revisions, forged outcomes and privacy checks.

Only use the fixed synthetic fixture. No provider values, message bodies, labels,
actions, source text or file paths travel. SHA-256 detects changes against a
trusted pin. The adjacent checksum alone cannot authenticate observations.
Replay assumes a trusted build and stable local sources. It reproduces the
checked decision, leaving renderer hit testing and geometry as recorded evidence.
The full measurement payload, winning style, native delivery, presentation
and provider result remain unknown. The wider cases are host controls.
