# Headless harness timing

We ran the Lumen backend inside the Lumen-enabled Sheprd ACP helper. Each
external agent ran through its usual bridge in the same helper build. This
test excludes terminal rendering, typing and live inference. The offline
`lm` preview and its minimal HTTP client play no part.

## Burst results

Seven fresh sessions per agent, each with 100 sequential prompts. The launch
order rotated one place per round. Each harness occupied every position once.
All 4,900 turns returned the expected text and reached idle. Each turn got
the same 12 text events in a single prebuilt write with no deliberate delay.

| Agent | First text ms | Idle ms | P95 idle ms | 100 turns ms | PSS at 100 MiB | Growth MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Pi-Bolt | 0.531 | 0.651 | 1.360 | 76.3 | 77.26 | +4.39 |
| Lumen | 0.554 | 0.677 | 1.127 | 77.6 | 31.07 | +0.51 |
| Pi | 1.143 | 1.339 | 3.269 | 169.3 | 162.65 | +32.20 |
| Claude Code | 4.051 | 4.896 | 7.409 | 532.2 | 172.85 | +8.26 |
| Codex | 10.477 | 13.779 | 18.055 | 1,435.0 | 223.84 | +28.96 |
| OpenCode | 18.175 | 19.916 | 30.810 | 2,140.4 | 539.35 | +110.69 |
| fx | 19.994 | 20.180 | 20.868 | 1,989.3 | 57.63 | +18.74 |

First text and idle are medians of 700 turns per agent, measured from
the prompt command through the first nonempty agent text and the ACP idle
event respectively. P95 uses nearest rank. The session column gives the
median of seven sums of 100 prompt-to-idle intervals, excluding startup,
resource sampling pauses and teardown. Lumen sessions ranged from 68.6
to 87.2 ms and Pi-Bolt from 67.7 to 82.7 ms. The difference between their
medians is too small to identify a consistent winner on this shared host.

PSS is Linux proportional set size across the helper and its descendants,
excluding the driver and mock. We sampled 150 ms after turns 1, 10, 50
and 100. The final two columns are medians of the last sample and of the
within-session change from turn 1. Growth includes retained history, caches
and runtime allocation. These observations alone cannot establish a leak.

The [burst journal](harness.jsonl.gz) includes per-turn times to request
headers, start of first write, first text and idle. All use the same
monotonic clock. The median ratio of server accept through first write
to prompt-to-idle was 10.07% for Lumen and 6.71% for Pi-Bolt. This includes
reading and validating history. It excludes connection setup and scheduling
before accept. We kept the full measured time, since client and server work
can overlap. The mock’s contribution is material for sub-millisecond turns.

## Paced check

In a separate [21-turn check](paced.jsonl.gz) we sent the same prebuilt SSE
events one word at a time with 20 ms between writes. Each agent emitted first
text before the last fragment was due on all three prompts. The nominal
220 ms delay stays out of the burst table. This tests incremental delivery
with a fixed cadence. It does not model tokenization or network jitter.

## Repeat

We ran on a Linux Ryzen 9 9950X3D host with Bubblewrap, Python 3.14 and
psutil. The [seven-agent replay package](https://github.com/moonframehq/moonframe/blob/56061a2bb920c224ae9afc741ccab85aeeb99e4d/website/site/lumen/study/replay.zip)
in #978 contains the setup instructions and patches. Follow its README to
prepare the evaluator at Sheprd `990e66c6` with `evaluator.patch`, and a
Lumen-enabled helper at `cbc55326` with the supplied Moonkit changes.
Use the evaluator's patched scripts directory as `PYTHONPATH` and set
`HELPER` to the helper executable. Put the native release binaries for Pi
1.12.0, Pi-Bolt 1.7.4, Codex 0.180.0, Claude Code 2.1.358, OpenCode 2.7.0
and fx 0.0.21 on PATH. The helper and agent digest prefixes in the journal
match the replay package. This run uses shorter replies and a different
server, host and schedule than the study in #978.

From `apps/lumen`, use the following commands. The report needs only the
Python standard library and works with either compressed or plain JSONL.

```sh
cargo rustc --locked --release --features fixture --bin lm-mock -- -C opt-level=3
python3 -B bench/harness.py --helper "$HELPER" --rounds 7 > burst.jsonl
python3 -B bench/harness.py --helper "$HELPER" --turns 3 --pace-ms 20 > paced.jsonl
python3 -B bench/report_harness.py burst.jsonl
python3 -B bench/report_harness.py bench/harness.jsonl.gz
```

Each chat uses a fresh home, workspace and loopback-only namespace. The
driver takes a private copy of each binary and mounts only the selected
agent alongside the helper. Pi and Pi-Bolt use the same Pi bridge. Claude
Code uses Messages and the rest use OpenAI Responses. The mock checks the
scripted prompts and prior replies. The driver rejects missing turn
completions, wrong answers, tool calls and swapped sessions. System context,
tool schemas (4–23 tools advertised) and session storage vary by agent.
