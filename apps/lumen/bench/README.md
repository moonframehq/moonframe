# Interactive terminal benchmarks

These Linux tests measure bytes returned to a 92×30 pseudo-terminal. They
exclude the terminal emulator, display presentation and model response time.
The recorded run used an AMD Ryzen 9 9950X3D and the release build of lm.
Use Python 3.11 or newer and psutil. Run from `apps/lumen`.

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
cargo build --locked --release --features fixture
python3 -B bench/test_stream.py
python3 -B bench/stream.py > /tmp/turns.csv
cargo build --locked --release
```

Use Linux with Bubblewrap, a working network namespace and psutil installed
for `/usr/bin/python3`. Put the native executables on PATH (the driver also
recognizes the OpenCode npm shim). Run from the preview directory with the
default Cargo target directory. The last command restores the offline build.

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
| lm test client | 0.73 | 0.88 | 0.47 | 3.00 | 0 |
| Pi-Bolt | 17.26 | 17.78 | 1.77 | 44.80 | 6 |
| Pi | 18.73 | 34.39 | 3.09 | 96.62 | 4 |
| Codex | 24.01 | 33.41 | 12.08 | 196.85 | 11 |
| OpenCode | 52.15 | 85.33 | 28.73 | 480.39 | 10 |
| Claude Code | 118.66 | 134.08 | 15.23 | 151.60 | 13 |

Each value is the median over 18 turns. Times start at Enter. Request ends at
the server’s request headers, first text and tail at the leading marker of
each paragraph. Tail can precede model-client cleanup. RSS includes visible
descendants 350 ms later. Request bytes count the main request body only.
The Lumen control measures a small HTTP client and Bare renderer without a
full agent. System context, tools and session persistence vary across apps.
Treat these measurements as a short scripted interaction, with no claim
about live model speed or a production Lumen backend.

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

All frames matched. The default shorter run samples the ends of each file.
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
