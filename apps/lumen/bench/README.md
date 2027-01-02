# Interactive terminal benchmarks

These Linux tests measure bytes returned to a 92×30 pseudo-terminal. They
exclude the terminal emulator, display presentation and model response time.
The recorded run used an AMD Ryzen 9 9950X3D and the release build of lm.
Use Python 3.11 or newer and psutil. Run from `apps/lumen`.

For Lumen’s live Moonkit TUI, workspace tools and GitHub Copilot CLI, see the [direct CLI comparison](DIRECT.md).
It runs native headless clients and interactive terminals against the
Rust fixture without ACP.

For the separate Lumen ACP worker and six other agents without a terminal, see
[Headless harness timing](HARNESS.md). The burst comparison covers 4,900
turns. A separate paced check exercises incremental delivery.

## Interactive regression tests

Run these from `apps/lumen` with tmux and Python's standard library.

```sh
cargo build --release --locked --features headless --bin lm
python3 -B bench/test_terminal.py -v
python3 -B bench/test_streaming.py -v
python3 -B bench/test_tool_switch.py -v
```

Each walkthrough starts a separate tmux server, disposable home and local
Responses endpoint. It sends keys and pastes to the real chat, waits for
visible text and checks the requests that reached the endpoint. Failures
include the last screen when expected text never appears. Use `-k cancel`
to replay the cancellation cases, `-k pane` for pane transitions, or
`-k paste` for paste handling. The overlay walkthrough exercises paging,
hiding and reopening a scrolled panel, and resizing across 92 columns.
The tool walkthrough checks model changes after panel calls, recovery after
a rejected switch, and workspace operations in an isolated directory. It
checks call IDs and results at the provider boundary. For timing-sensitive
changes, repeat the suite with fresh sessions.

```sh
(
    set -e
    for seed in $(seq 4569 4578); do
        PYTHONPATH=bench python3 -B -m unittest -q test_terminal test_streaming test_tool_switch
        python3 -B bench/editing.py --seed "$seed"
    done
)
```

The product test suite discovers these tests automatically and skips them
if tmux is missing. To replay just the randomized editor test, run
`python3 -B bench/editing.py --seed 4569`. Each seed generates 60 prompts
across the four themes with 3,600 editing keys, changing terminal dimensions
between prompts. A separate editor tracks the expected text. Replay a failure
by running the same seed again.

For the SSH pass, run the same test inside a Sheprd Linux VM. Point
`LM_TEST_BIN_DIR` at a directory containing an executable `lm` wrapper.
Have the wrapper run the build via `ssh -tt` to loopback inside that VM,
forward the test's temporary `HOME` and `XDG_CONFIG_HOME` and pass through
the arguments. Both sides must share the same filesystem and loopback
interface. Use a disposable SSH identity. No provider credentials are needed.

## Live history during a reply

```sh
cargo build --release --locked --features headless,fixture --bins
python3 bench/hidden.py
```

The local Rust fixture pauses the seventh reply after its first paragraph.
The driver types a draft and pages up in a 92×30 PTY. It releases the rest
of the reply and counts bytes for 250 ms. The pinned page should emit zero
bytes. End must then reveal the final paragraph. The draft keeps the input
hint from changing on completion.

## Side pane

```sh
python3 -B bench/pane.py --rounds 3 /tmp/lm-before target/release/lm
```

A scripted reply fills all eight sections with the most rows they accept. The
driver then checks that the idle window writes nothing for 500 ms and times
300 keys in a 92×30 PTY. Builds without the pane refuse the calls, so their
full run measures the chat alone. Three alternating rounds per build:

| Build | Pane | Median key ms | P95 ms | RSS MiB | Tool definitions |
| --- | --- | ---: | ---: | ---: | ---: |
| Before | empty | 0.073 | 0.125 | 6.2 | 2 bytes |
| Before | full | 0.066 | 0.113 | 7.2 | 2 bytes |
| With pane | empty | 0.066 | 0.074 | 6.8 | 1,076 bytes |
| With pane | full | 0.072 | 0.117 | 7.9 | 1,076 bytes |

For the live editor changes, three more alternating rounds on one Linux host
compared `ac8dac3ef` with the edited build (headless release, opt-level 3,
16 codegen units, LTO off). Both emitted zero idle bytes.

| Pane | Median key ms before → after | P95 ms | RSS MiB |
| --- | ---: | ---: | ---: |
| Empty | 0.040 → 0.037 | 0.050 → 0.049 | 8.6 → 9.0 |
| Full | 0.044 → 0.044 | 0.058 → 0.052 | 9.8 → 9.9 |

For the live model and draft indicators, four alternating rounds of
`bench/pane.py` on the same Linux host compared `882556b22` with the
updated build using the same compiler options. Both emitted zero idle
bytes. The changes in median latency varied in direction between runs.

| Pane | Median key ms before → after | P95 ms | RSS MiB |
| --- | ---: | ---: | ---: |
| Empty | 0.065 → 0.040 | 0.100 → 0.069 | 8.7 → 8.8 |
| Full | 0.051 → 0.069 | 0.112 → 0.106 | 9.8 → 10.0 |

To measure typing after a large paste, add `--multiline` to the pane
benchmark. It pastes 61 KiB containing tabs and CRLF before typing the
same 300 keys. Four alternating rounds on the same Linux host compared
the preceding live model build above with the updated editor and overlay
using the same release options. Both builds emitted zero idle bytes.

| Draft | Pane | Median key ms before → after | P95 ms | RSS MiB |
| --- | --- | ---: | ---: | ---: |
| Empty | Empty | 0.040 → 0.040 | 0.061 → 0.049 | 8.7 → 9.2 |
| Empty | Full | 0.043 → 0.044 | 0.051 → 0.065 | 9.9 → 10.2 |
| 61 KiB | Empty | 0.159 → 0.040 | 0.221 → 0.080 | 9.0 → 9.2 |
| 61 KiB | Full | 0.146 → 0.052 | 0.201 → 0.100 | 10.5 → 10.5 |

Use `bench/pane.py --picker --rounds 4` with the same two binary arguments
to time filtering 1,000 model IDs. Each round types `abcdef` and clears the
filter 50 times. All IDs match every prefix. The timing covers the 300
typed keys and excludes Ctrl+U. Four alternating rounds after the tmux
walkthroughs compared the preceding multiline build with the paged picker
on the same host and release settings. Neither build wrote idle frames.

| Pane | Median key ms before → after | P95 ms | RSS MiB |
| --- | ---: | ---: | ---: |
| Empty | 0.053 → 0.054 | 0.077 → 0.102 | 9.6 → 9.8 |
| Full | 0.059 → 0.060 | 0.111 → 0.126 | 10.2 → 10.5 |

For the waiting indicator and command recovery changes, four alternating
rounds of `bench/pane.py` compared the preceding paged picker build with
the updated release on the same host. Both builds emitted zero idle bytes
and wrote zero bytes during the pinned reply in `bench/hidden.py`.

| Pane | Median key ms before → after | P95 ms | RSS MiB |
| --- | ---: | ---: | ---: |
| Empty | 0.045 → 0.046 | 0.075 → 0.059 | 8.7 → 9.3 |
| Full | 0.050 → 0.050 | 0.078 → 0.088 | 9.8 → 10.4 |

## Live resize

Build both revisions with the same options as the [direct comparison](DIRECT.md)
and save the older binary before rebuilding. Pass one or more binaries to
run them consecutively on the same host.

```sh
python3 -B bench/reflow.py /tmp/lm-before target/release/lm target/release/lm /tmp/lm-before
```

Each run streams 8,100 lines of 190 ASCII characters from a local Responses
server into a 40-row PTY. After the final marker arrives, the driver alternates
between 200 and 201 columns twelve times and measures from the resize syscall
to the first terminal escape sequence. This excludes terminal painting.

| Linux run order | Median ms | Max ms |
| --- | ---: | ---: |
| e43262f51 | 22.116 | 24.547 |
| Cached wrap offsets | 0.731 | 3.380 |
| Cached wrap offsets | 0.169 | 0.751 |
| e43262f51 | 22.409 | 26.706 |

The driver now repeats this with unbroken, spaced and accented lines, and
between 100 and 101 columns, where every line wraps. Each cell is the median
ms of two alternating runs on a busy host:

| Lines at 100 columns | Wrap anywhere | Wrap at words |
| --- | ---: | ---: |
| Unbroken ASCII | 0.090, 0.124 | 0.249, 0.181 |
| ASCII words | 0.129, 0.128 | 0.161, 0.182 |
| Accented words | 1.637, 0.451 | 2.443, 2.734 |

The slowest single resize took 5.7 ms with word wrapping and 7.1 ms before.

## Model switching after tool calls

Run `python3 -B bench/session_memory.py --switch target/release/lm` on Linux.
The local provider drives a 100-turn tmux conversation with 99 model changes
and 20 panel updates. The driver checks the chosen model, displayed stage,
and pairing of tool calls and results through compaction. It samples client
RSS in KiB. This test uses no credentials.

To repeat the live check with your own Codex login, start `lm --codex`.
This sends prompts to Codex and uses your plan. Ask the model to use the
panel tool to display a single word. Switch with Ctrl+K and ask the new
model to replace that word using the same panel ID. Switch back and ask
for both words in order. Keep device codes and credentials out of test logs.

## Long interactive sessions

```sh
python3 -B bench/session_memory.py --chat /tmp/lm-before target/release/lm
```

This test runs each Linux build in tmux for 180 turns with 750 numbered
lines per reply. Every 30 turns it visits the oldest retained page, shrinks
the terminal from 92×30 to 40×13 and checks the last reply after pressing
End. It measures the Lumen process alone. The driver releases each recorded
request after checking the prompt.

Two consecutive runs on the same machine compared the live editor before
and after adding interrupted prompt recovery. Both used the same release
settings as the editor comparison. At turn 30 and every sample afterward,
the provider received 30 input messages.

| Turn | Before RSS (KiB) | With recovery RSS (KiB) |
| ---: | ---: | ---: |
| 1 | 9,392 | 9,900 |
| 30 | 13,084 | 13,564 |
| 60 | 13,616 | 14,144 |
| 120 | 13,612 | 14,184 |
| 180 | 13,784 | 14,352 |

In three alternating rounds of `bench/pane.py`, median key latency went
from 0.069 to 0.070 ms with an empty pane and 0.075 to 0.061 ms with a
full pane. Both builds emitted zero bytes during the idle checks.

## Long headless sessions

Run `python3 -B bench/session_memory.py /tmp/lm-before target/release/lm`
on Linux with the same builds as the resize comparison. A local Python
Responses fixture supplies 120 replies of 48,000 ASCII bytes each. The
driver checks every reply and records the client's resident memory after
each sampled turn. These numbers exclude the fixture and measure the
whole client process, including the allocator and runtime.

| Turn | e43262f51 RSS (KiB) | 862f60fec RSS (KiB) |
| ---: | ---: | ---: |
| 1 | 7,832 | 8,136 |
| 25 | 11,168 | 10,384 |
| 50 | 12,752 | 9,408 |
| 100 | 17,672 | 10,504 |
| 120 | 19,612 | 9,388 |

In this paired run, provider input at turn 120 contained two messages
before the change and 20 after it. The client now retains the compacted
conversation and limits committed history to 2 MiB or 4,096 messages.
RSS varies across runs. The history limit applies to serialized messages.

## Input and startup

```sh
cargo build --release --locked
python3 bench/compare.py --rounds 12 lm opencode pi pi-bolt codex claude > /tmp/terminals.csv
```

| App | First typed character (ms) | Median key (ms) | p95 key (ms) | RSS (MiB) |
| --- | ---: | ---: | ---: | ---: |
| lm preview | 1.60 | 0.150 | 0.238 | 2.87 |
| Pi-Bolt 1.7.4 | 11.44 | 0.205 | 0.443 | 41.43 |
| Pi 1.12.0 | 240.99 | 0.855 | 2.388 | 91.89 |
| Claude Code 2.1.358 | 88.65 | 1.255 | 2.309 | 135.26 |
| Codex 0.180.0 | 360.16 | 1.924 | 2.412 | 173.77 |
| OpenCode 2.7.0 | 317.03 | 2.808 | 8.293 | 434.51 |

[Raw trials](trials.csv) cover twelve launches per app in rotating order.
Install [Pi-Bolt 1.7.4](https://github.com/opensec-git/Pi-Bolt/releases/tag/pi-bolt-v1.7.4)
as `pi-bolt` beside stock `pi`. We used the Linux x64 build with JIT off
(SHA-256 `2174492f6b98babf8f7aedc66c597835affd0f43dc9362d0129288fcf195eeea`).

Each trial runs the installed CLI in a fresh temporary home and empty
workspace with a minimal environment. The OS file cache can be warm.
OpenCode uses `--standalone` to include its private server. Pi and Pi-Bolt trust only
the disposable workspace. Codex and Claude use local placeholder endpoints
and preconfigured onboarding. No real credentials are supplied. The script
sets HTTP proxies to an unused loopback port. This is not network isolation.

After an app-specific screen marker the driver verifies kernel echo is off,
types Ω, and measures from process launch until the app writes Ω. After
500 ms it measures 16 distinct UTF-8 keystrokes, spaced at least 50 ms
apart. It never presses Enter. A missing marker or a timeout fails the run.
Key percentiles pool 192 samples per app. Other columns are medians of the
twelve runs. RSS sums the CLI and visible descendants after settling and can
double-count shared pages. Check marker text again if upgrading a CLI.

Lumen runs offline fixtures. Other applications initialize different services
and load different amounts of state. These are observations of the complete
programs under these settings. They do not isolate UI framework costs or
establish performance with a real Lumen backend.

## Shared streaming test

```sh
cargo build --locked --release --features fixture --bin lm
cargo rustc --locked --release --features fixture --bin lm-mock -- -C opt-level=3
python3 -B bench/test_stream.py
python3 -B bench/stream.py > /tmp/turns.csv
cargo build --locked --release
```

Use Linux with Bubblewrap, a working network namespace and psutil installed
for `/usr/bin/python3`. Put the native executables on PATH (the driver also
recognizes the OpenCode npm shim). Run from the preview directory with the
default Cargo target directory. The last command restores the offline build.
The speed override applies only to the server. The preview retains its
size-optimized release settings.

![Three scripted replies in the opt-in lm benchmark build](../docs/fixture.png)

[Raw turns](stream.csv) cover six rotating rounds of three prompts per app.
Fresh homes, cleared environments and a loopback-only network keep real
providers and accounts out of these runs. A new server for each client sends
the same two paragraphs over OpenAI Responses. Claude Code uses a Messages
adapter for that stream. The model label is gpt-5.4. No inference or tools
run. The driver checks the current prompt and prior scripted conversation,
holds the second fragment until the first marker reaches the PTY, and fails
on unexpected generations, missing markers or incomplete requests. Codex made
six additional title calls, answered separately and counted in the CSV.

| Client | First text ms | Tail ms | Request ms | RSS MiB | Tools offered |
| --- | ---: | ---: | ---: | ---: | ---: |
| lm test client | 0.27 | 0.40 | 0.16 | 3.01 | 0 |
| Pi-Bolt | 16.86 | 17.25 | 1.25 | 44.73 | 6 |
| Pi | 18.57 | 34.65 | 3.01 | 96.72 | 4 |
| Codex | 24.20 | 33.68 | 12.24 | 197.36 | 11 |
| OpenCode | 53.22 | 85.81 | 30.16 | 473.92 | 10 |
| Claude Code | 117.61 | 133.34 | 14.41 | 151.12 | 13 |

Each value is the median over 18 turns. Times start at Enter. Request ends at
the server’s request headers, first text and tail at the leading marker of
each paragraph. Tail can precede model-client cleanup. RSS includes visible
descendants 350 ms later. Request bytes count the main request body only.
The Lumen control measures a small HTTP client and Bare renderer without a
full agent. System context, tools and session persistence vary across apps.
Treat these measurements as a short scripted interaction, with no claim
about live model speed or a production Lumen backend.

## Delivery modes

Both drivers support burst and paced delivery with the same 12 text events
and identical response bytes for a given wire protocol. The default TUI
test retains its separate two-paragraph gate. The default headless test
uses burst delivery.

| Driver option | Rust server | Behavior |
| --- | --- | --- |
| Omit in `stream.py` | `--gated` | Hold the second paragraph until the first marker reaches the PTY |
| `--pace-ms 0` | `--burst` | Send all events in one write, with no intentional wait |
| `--pace-ms 20` | `--paced-ms 20` | Send the first word immediately and the rest at 20 ms intervals |

Use `python3 -B bench/stream.py --rounds 1 --pace-ms 20` to exercise the
terminal clients with pacing. Without gating both markers may appear in
one PTY read. Equal times are valid. The tail marker starts the second
paragraph, so it precedes the final word in paced mode. The headless driver
instead waits for the complete reply and the idle event.

## Rust mock server

[`lm-mock`](mock/main.rs) binds an ephemeral IPv4 loopback port. It serves
one scripted client at a time. Python drives the PTY and signals when to
release the tail over a pipe. Rust prepares the SSE batches before launch,
reuses the body buffer, checks the conversation and writes each batch with
TCP_NODELAY. No thread creation or response serialization occurs per turn.

To inspect the fixture independently, start `target/release/lm-mock lm 1`.
Copy the printed base URL into `BASE` in another shell and run the following.
The server exits after one turn. Without the driver it releases both parts
immediately. It accepts the benchmark protocol, not arbitrary chat prompts.

```sh
curl -N "$BASE/responses" -H 'Content-Type: application/json' \
  -d '{"model":"gpt-5.4","stream":true,"input":[{"role":"user","content":"Review example 001"}]}'
```

For Claude Code use `lm-mock claude 1`, POST to `$BASE/messages` and use
`messages` instead of `input`. The timed driver uses `--gated` and a fresh
server per launch. It excludes the server process from client RSS.

**Server cost in the TUI run.** In [stream.csv](stream.csv),
`server_first_us` measures from just after accept through reading and
validating the request and writing the first batch. Across the 108 turns
the median was 68.64 µs and p95 was 160.97 µs. The median per-turn ratio
to first text ranged from 0.08% to 0.57% across the five full agents and
was 13.56% for the minimal lm control. This interval excludes connection
setup and scheduling before accept. `server_tail_us` times the final
write after release, excluding the deliberate gate wait. Its median was
12.23 µs. All end-to-end TUI measurements retain these costs.

**Standalone timing.** Run `python3 -B bench/measure_mock.py > /tmp/mock.csv`
after building the server. This includes a fresh TCP connection, request and
receipt of the first marker. Full time continues through release and EOF.
Process startup and prompt construction happen before timing.

[Recorded trials](mock.csv) rotated three implementations over 50 rounds
on the same host. Each used two three-turn chats per round, one with
56,000 bytes of padding in the instructions. The padding exercises transfer
and parsing, without reproducing the structure of a real tool catalogue.
The Python baseline used the server from `fe056685e` in a separate process,
with the same pipe gate as the Rust builds. The size build used the normal
release profile. Both Rust builds ran the same source.

| First marker, median / p95 (µs) | Small | +56,000 bytes |
| --- | ---: | ---: |
| Python | 353.16 / 496.18 | 395.07 / 582.04 |
| Rust, size | 28.15 / 93.35 | 39.32 / 107.95 |
| Rust, speed | 25.65 / 75.16 | 36.55 / 95.88 |

## Shared scrollback test

Install the headless terminal in an empty folder and make it available to Node.

```sh
deps=$(mktemp -d)
npm install --prefix "$deps" --ignore-scripts @xterm/headless@6.0.0
NODE_PATH="$deps/node_modules" python3 -B bench/resume.py > /tmp/pages.csv
```

The [recorded views](resume.csv) cover six rotating rounds. Each app opens
the same 10,000 numbered 62-character lines. We wrote native session records
for 100 user/assistant pairs, imported OpenCode’s session before timing and
used the plain-text transcript for lm. No model ran. Open time includes launch.
RSS sums the visible process tree 500 ms after detecting the final line.

| App | Open tail ms | Median page ms | p95 ms | Median row shift | RSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| lm preview | 1.71 | 0.204 | 0.317 | 26 | 2.88 |
| Pi-Bolt | 26.57 | 0.400 | 0.744 | 20 | 43.34 |
| Claude Code | 88.76 | 0.888 | 16.461 | 12 | 152.80 |
| OpenCode | 440.00 | 1.677 | 4.270 | 21 | 451.78 |
| Pi | 304.82 | 1.832 | 4.657 | 20 | 118.38 |
| Codex | 381.07 | 2.384 | 3.221 | 22 | 189.30 |

The driver sends eight Page Up keys and eight Page Down keys per run with a
120 ms observation window per key. It decodes captured output after exit,
finding the longest block of consecutive matching lines at the end of each
window. Each block must contain at least eight matching lines, move in the
requested direction and return to the tail on the last key. Timing stops at the
first chunk after which the block stays unchanged. Shift is the absolute change
in its first line. App-specific page sizes and state loading differ. Timing
percentiles pool 96 page keys per app. This samples the end of the history.

## Full scrollback traversal in lm

```sh
python3 -B bench/scroll.py --steps 40000
```

The driver writes deterministic 80-column ASCII records, starts lm at EOF,
pages back to the beginning and forward to the end. It decodes the terminal
updates and compares every visible body cell against an independent read of
the expected rows. One line overlaps adjacent pages. Page timing ends at the
frame terminator before verification. Peak process RSS comes from Linux
VmHWM and excludes the fixture generator, terminal and OS file cache. Files
were freshly generated and likely in cache. Only lm ran this workload.

| Transcript | Verified frames | Open tail (ms) | Median page (ms) | p95 (ms) | Max (ms) | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 10,000 lines | 770 | 1.386 | 0.150 | 0.240 | 1.191 | 3.04 |
| 1,000,000 lines | 76,924 | 1.926 | 0.155 | 0.253 | 3.226 | 3.04 |

All frames matched. The table includes a redundant Home at the start of each
file. The current driver skips that key because the reader now suppresses
unchanged frames. A fresh full traversal verified 769 and 76,923 frames.
The default shorter run samples the ends of each file.
The Rust suite separately exercises long lines, Unicode, resizes, empty files,
control characters, cache evictions, short reads and burst navigation.

## Cost of adding the reader

Back-to-back runs of `measure.py` on this host against 3d0acff37 and the
updated release build used 30 warm launches each. This older smoke test
measures the footer marker, earlier than the typed-character test above.

| Metric | Before | After |
| --- | ---: | ---: |
| Binary KiB | 603.6 | 642.6 |
| Median footer ms | 0.599 | 0.539 |
| Median Ctrl K ms | 0.120 | 0.121 |
| Median RSS KiB | 2,888 | 2,960 |
| Idle output bytes in one second | 0 | 0 |
