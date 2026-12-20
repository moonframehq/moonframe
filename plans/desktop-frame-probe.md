# Desktop 19 · Frame timing on GPUI and Rune

Replay the [Inbox provider](desktop-responsiveness.md) and [covered peer](desktop-reveal.md)
campaigns from the repo root. Python 3 and the checked-in recordings suffice.

```sh
python3 -B scripts/explorer/desktop/desktop_report.py | diff -u scripts/explorer/desktop/summary.csv -
python3 -B scripts/explorer/desktop/frame_probe.py
python3 -B -m unittest discover -s scripts/explorer/desktop -v
python3 -B scripts/explorer/desktop-reveal/verify_recovery.py -v
```

## What the archive shows

Both hosts changed the foreground row before the blocked provider was
released on every blocked click. These are the 16 December 2026 VirtualMac
builds at `6df26c21`. The original CSV reproduces byte for byte. The new
analysis adds threshold counts, explicit gaps and peer recovery to the same
evidence. There was no renderer change or new hardware run.

Warm mouse post to first changed guest pixel, active inspection, milliseconds.
Each cell has four fresh processes with eight warm clicks each. The control
acknowledges before idle. The blocked process acknowledges after all clicks.

| Host | Provider | p50 | p95 | p99 | > 8.33 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| GPUI | Done | 40.8585 | 54.882 | 55.434 | 32/32 |
| GPUI | Blocked | 41.121 | 53.058 | 53.772 | 32/32 |
| Rune | Done | 31.370 | 39.811 | 39.975 | 32/32 |
| Rune | Blocked | 31.923 | 43.125 | 67.869 | 32/32 |

* The p50 is the median. Nearest-rank p95/p99 describe this sample only.
  Here p99 equals the maximum. First clicks in fresh processes are separate
  from warm clicks. OS caches were warm. No boot-cold timing is available.
* All 288 Inbox and 24 peer clicks exceeded 8.33 ms to first observed change.
  The guest display timestamps usually advance by 16.67 ms and can skip
  samples. These exceedances cannot count missed renderer deadlines.
  `near` starts the final observed run within 20 levels of target RGB across
  the patch. Its active blocked warm median was 41.121 ms on GPUI and
  352.991 ms on Rune. Keep it separate from first change.
* Idle interrupt wakes per nominal one-second interval had active blocked
  medians of 15 and 12.5 respectively. The process counters exclude the
  worker. Inspection starts after idle. Complete window capture callbacks
  can include window effects and startup work.
* Each peer arm has one launch and six clicks. Both blocked peers still
  sampled blue after acknowledgement while covered. Both delayed display
  samples and the final window snapshot showed yellow after raising the
  same peer. Controls were yellow throughout the recovery check. Covered
  capture can be stale. The scheduled snapshots establish eventual recovery
  only. The verifier expects this historical covered color pattern.
* Blank numeric cells with `unavailable` mean the traces have no matching
  host draw end, actual presentation timestamp or hidden redraw counter.
  Measuring these requires linking the input and changed state to a host
  draw and a nonzero presentation receipt for that same frame, plus
  per-window draw counts bracketed by verified coverage. Neither the
  display stream nor the peer acknowledgement supplies those signals.

The report validates both campaigns before writing CSV. Keep full blocks in
collection order with matching executable hashes. Pilots are excluded.
The observer takes its reference before posting, but the display clock can
lead callback delivery. Reject references more than 50 ms from post in either
direction (three nominal guest refresh intervals). Require ordered samples,
a complete color transition, valid provider gates, monotone idle counters
and stable peer identity. Every active click needs at least one fresh reply
among three requests. Stale replies are counted per launch separately from
pixel evidence. Use the original report for paired differences and startup.

## Repeat on a new build

No new collector is needed. For a live comparison repeat the following in
each checkout on the same hardware with fresh paths. Record revisions,
machine, guest version and load alongside the results. Build from the repo
root on macOS with dependencies already available. Both builds share an
output name, so copy each immediately.

```sh
set -eu
export CARGO_BUILD_JOBS=3 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p target
mkdir target/frame19
d=target/frame19/desktop
mkdir "$d"
cargo build --offline --locked --release -p moonframe-app --no-default-features --features gpui,messaging --example window_agent
cp target/release/examples/window_agent "$d/gpui"
cargo rustc --offline --locked --release -p moonframe-app --no-default-features --features rune --example window_agent -- -C linker="$PWD/scripts/explorer/presentation/clang"
cp target/release/examples/window_agent "$d/rune"
bash scripts/explorer/desktop/stage.sh "$d"
cp -R "$d" target/frame19/desktop-reveal
bash scripts/explorer/desktop-peer/prepare.sh target/frame19/desktop-reveal
python3 -B scripts/explorer/desktop-reveal/prepare.py target/frame19/desktop-reveal
```

Transfer `frame19` to a reserved VirtualMac with one 1280 × 720 point
display at 2×, Accessibility, event posting and Screen Recording authorized.
**Guest only, these commands post real input.** Keep the guest awake and
uncontested. From inside the copied `frame19` directory run in Bash with
no inherited Moonframe settings. Keep stderr and stop on failure.

```bash
set -euC
for stage in desktop desktop-reveal; do
  (
    cd "$stage"
    swiftc -O -parse-as-library -D PIXEL -D PICK marker.swift trace.swift -o pick
    ./gpui --no-user --check
    ./rune --no-user --check
    if [[ "$stage" == desktop ]]; then
      swiftc -O -parse-as-library access.swift -o access
      python3 -B run.py 0 --pilot --clicks 2 > pilot.jsonl
      for i in 0 1 2 3; do
        python3 -B run.py "$i" > "block$i.jsonl"
      done
    else
      swiftc -O -parse-as-library peer.swift -o peer
      swiftc -O -parse-as-library reveal.swift -o reveal
      python3 -B recovery.py -1 > pilot.jsonl
      python3 -B recovery.py 0 > paired.jsonl
    fi
    shasum -a 256 gpui rune app/mods/*/main.luau app/providers/gate/worker.py *.jsonl > builds.sha256
  )
done
```

Copy both stage directories back under a fresh `target/frame19-results/`.
From the repo root verify the transfers, then run the new report.
The separate minimal and native probes in `extras.py` are only needed
for the legacy report.

```sh
set -e
(cd target/frame19-results/desktop && shasum -a 256 -c builds.sha256)
(cd target/frame19-results/desktop-reveal && shasum -a 256 -c builds.sha256)
python3 -B scripts/explorer/desktop/frame_probe.py --raw target/frame19-results
```
