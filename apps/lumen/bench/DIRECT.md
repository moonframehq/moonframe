# Direct CLI comparison

GitHub Copilot CLI 1.0.129, Pi 1.12.0 and Pi-Bolt 1.7.4 ran as persistent
processes. No ACP server, Sheprd helper, live inference or developer account
participated. Each process sent numbered prompts to the local Rust server in
a loopback-only Linux namespace. We also ran a separate terminal comparison
with four additional clients.

![Median latency and memory for direct headless and interactive CLI sessions](../docs/direct.png)

## Native headless clients

The [burst run](native.jsonl.gz) rotated the starting agent nine times.
Each agent occupied every starting position three times. Each session
contained 100 turns with full history. The server sent the same 12 text
events in a single write per turn. All 2,700 answers matched the script.

| Client | First text ms | Idle ms | P95 idle ms | 100 turns ms | PSS at 100 MiB | Growth MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Pi-Bolt | 0.340 | 0.372 | 1.034 | 47.6 | 44.78 | +4.28 |
| Pi | 1.075 | 1.229 | 2.943 | 152.6 | 115.93 | +28.13 |
| GitHub Copilot CLI | 5.468 | 8.467 | 10.710 | 859.6 | 252.78 | +45.72 |

Times run from submitting the prompt over a pipe to the first nonempty
text delta and to the native completion event. Copilot uses
`--headless --stdio` with `session.send` and `session.idle`. Pi and Pi-Bolt
use `--mode rpc` with `prompt` and `agent_end`. The driver checks the
acknowledgment, rejects unexpected tools and verifies the concatenated
deltas. The session column is the median of nine sums of 100 turn times.
Startup and sampling pauses are excluded. The other timings are medians
or nearest-rank P95 across 900 turns per client.

The mock checked every scripted user message and prior reply. It accepted
Copilot’s timestamp prefix on user messages. The median share of elapsed
turn time from server accept to first write was 1.96% for Copilot, 4.11%
for Pi and 10.51% for Pi-Bolt. These costs remain in the reported times.
The clients include different system prompts and advertise 16, 4 and 6
tools respectively. No tools ran. Adapter and prompt differences also
prevent isolating the cost of ACP by subtracting results from a different
study.

We summed the proportional set size of each agent process and its children
150 ms after turns 1, 10, 50 and 100. The last two columns give median
final PSS and median within-session change. Growth includes retained
history and caches. The collector and server are separate processes.

In a [paced check](native-paced.jsonl.gz) all nine prompts produced text
before the final word was due. The server spaced 12 events 20 ms apart.

## Interactive terminals

The [terminal run](direct-tui.csv) launched each executable directly in
a 92 × 30 PTY, rotating order over seven rounds of three prompts per app.
All 147 turns reached both markers. The Lumen preview uses a minimal
loopback client without agent tools. The full Lumen backend in the
[separate ACP study](HARNESS.md) requires the helper and is excluded here.

| Client | Request ms | First marker ms | Tail marker ms | RSS MiB | Tools |
| --- | ---: | ---: | ---: | ---: | ---: |
| Lumen preview | 0.17 | 0.30 | 0.63 | 2.99 | 0 |
| Pi-Bolt | 1.99 | 3.03 | 3.03 | 47.55 | 6 |
| Codex | 16.67 | 21.36 | 21.36 | 219.05 | 11 |
| Pi | 5.22 | 22.15 | 22.15 | 99.27 | 4 |
| Claude Code | 19.53 | 29.91 | 29.91 | 153.72 | 13 |
| OpenCode | 44.67 | 84.72 | 84.72 | 487.27 | 10 |
| GitHub Copilot CLI | 32.92 | 127.86 | 127.86 | 328.04 | 20 |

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
python3 -B bench/native.py --rounds 9 > direct.jsonl
python3 -B bench/native.py --turns 3 --rounds 1 --pace-ms 20 > paced.jsonl
python3 -B bench/report_harness.py direct.jsonl
python3 -B bench/report_harness.py bench/native.jsonl.gz

# Interactive comparison only
python3 -m pip install --target "$tools/terminal" pyte==0.8.2 wcwidth==0.2.13
cargo build --locked --release --features fixture --bin lm
PYTHONPATH="$tools/terminal" python3 -B bench/stream.py --rounds 7 --pace-ms 0 \
    lm opencode pi pi-bolt codex claude copilot > direct-tui.csv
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
