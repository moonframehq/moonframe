# Direct CLI comparison

Lumen, GitHub Copilot CLI 1.0.129, Pi 1.12.0 and Pi-Bolt 1.7.4 ran as persistent
processes. No ACP server, Sheprd helper, live inference or developer account
participated. Each process sent numbered prompts to the local Rust server in
a loopback-only Linux namespace. We also ran a separate terminal comparison
with seven clients, including the live Lumen TUI.

![Median latency and memory for direct headless and interactive CLI sessions](../docs/direct.png)

## Native headless clients

Each workload rotated launch order over eight rounds. Every agent occupied
each position twice. Each session contained 100 turns with full history.
The final reply always arrived in a single write of 12 text events.
All 6,400 answers matched the script.

### One real file read per turn

The [file-read run](native-read.jsonl.gz) prepared 100 distinct small text
files in each disposable workspace. Each turn took two Responses requests.
The server first requested a file by relative path with Lumen’s `read_file`,
Pi’s or Pi-Bolt’s `read`, or Copilot’s `view`. It required the matching
call ID and file-specific marker in the next request before answering.
Copilot’s permission round trip is timed. The driver approves a read once
only for the expected path. All 3,200 turns passed the original ID and
marker check. Those records cannot establish the exact number of tool
executions per turn.

The current driver also requires exactly one successful native read of the
expected path. The mock counts a read only after receiving a matching
`function_call_output` with the file marker. Reply markers now stay unique
past turn 13. A fresh one-round check verified 100 reads per client under
these rules. The timing table below reports the original eight rounds.

| Client | First text ms | Idle ms | P95 idle ms | 100 turns ms | PSS at 100 MiB | Growth MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Lumen | 0.624 | 0.663 | 1.028 | 65.0 | 7.56 | +1.30 |
| Pi-Bolt | 0.712 | 0.747 | 1.421 | 83.8 | 46.58 | +6.55 |
| Pi | 2.895 | 3.061 | 5.933 | 346.9 | 125.07 | +36.35 |
| GitHub Copilot CLI | 12.027 | 15.203 | 20.212 | 1551.4 | 272.44 | +59.76 |

### Tools available, no calls

The [text run](native.jsonl.gz) used one Responses request per turn.
These results include the same tool definitions as the read test.

| Client | First text ms | Idle ms | P95 idle ms | 100 turns ms | PSS at 100 MiB | Growth MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Lumen | 0.150 | 0.175 | 0.374 | 18.6 | 6.41 | +0.49 |
| Pi-Bolt | 0.366 | 0.400 | 1.154 | 52.5 | 42.67 | +4.25 |
| Pi | 1.141 | 1.326 | 3.206 | 172.0 | 115.27 | +27.55 |
| GitHub Copilot CLI | 5.434 | 8.485 | 11.791 | 881.5 | 254.11 | +46.78 |

### Method

`lm --headless --workspace .` runs the Moonkit harness and provider in process at
[4aa3617](https://github.com/moonframehq/moonkit/tree/4aa36172e63e349bf24b50d4c6ab37fdb461e648).
It reads JSON Lines, retains provider history in memory and emits tool events
and text deltas followed by `done`. The four clients offer 3, 6, 4 and 16 tools
in table order. System instructions, permission policies, result formatting
and persistence differ. Lumen has no system prompt or journal. This measures
each client as configured and does not establish parity on coding tasks.

Times run from submitting the prompt over a pipe to the first nonempty
text delta and to the native completion event. Copilot uses
`--headless --stdio` with `session.send` and `session.idle`. Pi and Pi-Bolt
use `--mode rpc` with `prompt` and `agent_end`. The driver checks the
acknowledgment, rejects unexpected tools and verifies the concatenated
deltas. The session column is the median of eight sums of 100 turn times.
Startup and sampling pauses are excluded. The other timings are medians
or nearest-rank P95 across 800 turns per client.

The mock checked every scripted user message and prior reply. It accepted
Copilot’s timestamp prefix on user messages. The median share of turn time
from server accept through first write on each request was 19.07% for Lumen,
15.35% for Pi-Bolt, 4.30% for Pi and 2.03% for Copilot with reads. The server
intervals are summed for both requests. With no calls these shares were
28.57%, 10.84%, 3.60% and 1.91%. All timings include these costs.

We summed the proportional set size of each agent process and its children
150 ms after turns 1, 10, 50 and 100. The last two columns give median
final PSS and median within-session change. Growth includes retained
history and caches. The collector and server are separate processes.

In a [paced check](native-paced.jsonl.gz) all 12 prompts produced text
before the final word was due. The server spaced 12 events 20 ms apart.

## Interactive terminals

The [terminal run](direct-tui.csv) launched each executable directly in
a 92 × 30 PTY, rotating order over seven rounds of three prompts per app.
All 147 turns reached both markers. Lumen ran `lm --chat --workspace .`
with the same three tools as the headless test. No tools ran here. The [separate ACP study](HARNESS.md) runs Lumen’s worker via the helper.

| Client | Request ms | First marker ms | Tail marker ms | RSS MiB | Tools |
| --- | ---: | ---: | ---: | ---: | ---: |
| Lumen | 0.40 | 0.54 | 0.59 | 8.08 | 3 |
| Pi-Bolt | 1.44 | 2.24 | 2.24 | 44.54 | 6 |
| Pi | 3.50 | 20.68 | 20.68 | 99.07 | 4 |
| Codex | 15.20 | 21.61 | 21.61 | 212.58 | 11 |
| Claude Code | 18.37 | 28.54 | 28.54 | 152.99 | 13 |
| OpenCode | 44.47 | 89.62 | 91.45 | 483.86 | 10 |
| GitHub Copilot CLI | 33.43 | 132.16 | 132.16 | 327.43 | 20 |

Each cell is a median across 21 turns. Timing starts at Enter. Request ends
on receipt of the HTTP headers. The first and tail measurements stop on
the PTY read containing the complete eight-letter marker at the start of
each paragraph. Both often appear in the same read in burst mode. A TUI
can buffer or animate the response before emitting a whole marker. For
Copilot, the driver also checks terminal cells with pyte when cursor moves
split a marker across status repaints. Timing excludes display presentation.
RSS includes visible descendants 350 ms after the second marker and can
double-count shared pages. These timing and memory definitions differ
from the native headless test above.

## Repeat

Use Linux with Bubblewrap and psutil for `/usr/bin/python3`. The recorded
run used a Ryzen 9 9950X3D and Python 3.14. Put the native Linux x64 agent
binaries on PATH. The terminal test also used OpenCode 2.7.0, Codex 0.180.0
and Claude Code 2.1.358. Run from `apps/lumen`.

```sh
tools=$(mktemp -d)
npm install --prefix "$tools" --ignore-scripts @github/copilot-linux-x64@1.0.129
ln -s "$tools/node_modules/@github/copilot-linux-x64/copilot" "$tools/copilot"
export PATH="$tools:$PATH"
echo "d1eadd609a339dfd7131a677b375885dee1eeedf27fffe93c06a40d1db0a5bb3  $tools/copilot" | sha256sum -c -

cargo rustc --locked --release --features fixture --bin lm-mock -- -C opt-level=3
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_OPT_LEVEL=3 \
    cargo build --locked --release --features headless --bin lm
python3 -B bench/native.py --read-file --rounds 8 > reads.jsonl
python3 -B bench/native.py --rounds 8 > direct.jsonl
python3 -B bench/native.py --turns 3 --rounds 1 --pace-ms 20 > paced.jsonl
python3 -B bench/report_harness.py reads.jsonl
python3 -B bench/report_harness.py direct.jsonl
python3 -B bench/report_harness.py bench/native.jsonl.gz

# Interactive comparison only
python3 -m pip install --target "$tools/terminal" pyte==0.8.2 wcwidth==0.2.13
PYTHONPATH="$tools/terminal" python3 -B bench/stream.py --rounds 7 --pace-ms 0 \
    lumen opencode pi pi-bolt codex claude copilot > direct-tui.csv
```

The driver starts each Copilot process with a fresh home and the following
[provider settings](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference).
The server selects a new ephemeral port for each session.

```sh
COPILOT_OFFLINE=true
COPILOT_PROVIDER_TYPE=openai
COPILOT_PROVIDER_BASE_URL=http://127.0.0.1:PORT/v1
COPILOT_PROVIDER_WIRE_API=responses
COPILOT_PROVIDER_TRANSPORT=http
COPILOT_MODEL=gpt-5.4
```

The interactive CLI uses these variables directly. Its only local setting
trusts the disposable workspace. In this release the native stdio server
requires an explicit inference provider in `session.create`. The driver
builds that registry from the same environment settings. The model name
is a fixture label. No credentials are passed.
