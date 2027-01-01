# First visible Lumen text on Linux

This opt-in test launches the real Simple or Sheprd desktop window, the
Lumen-enabled sheprd-acp and a private loopback provider. It uses fresh home, XDG,
D-Bus, daemon and control paths, Xvfb with its own Xauthority cookie, and the
Mesa Vulkan software driver. The driver uses its own X11 connection. It never
types into the desktop display.

Use a Linux machine with Landlock ABI 4, libseccomp development headers,
Vulkan headers, Mesa lavapipe, Xlib and XDamage development files, Xvfb,
xkbcomp, xdotool, a C compiler, Python 3.11+ with Pillow, dbus-daemon, Tesseract
with English data and a compatible herdr-core in /usr/bin. WebSocket tests
also require the Python websockets package (tested with 15.0.1). For Xvfb and
xdotool outside /usr, set XTOOLS to their common prefix containing bin/ and
lib/x86_64-linux-gnu/. Use trusted checkout and binary paths.

## Matching builds

Simple requires the Lumen integration in [Moonframe #974](https://github.com/moonframehq/moonframe/pull/974).
The benchmark checkout alone lacks the Models page, compatible chat protocol
and release checks. Use a separate checkout containing #974 for `MF` until
both changes land. Build the helper from [Sheprd #2981](https://github.com/sheprd-labs/sheprd/pull/2981)
at the revision pinned by that checkout. The reference pair is Moonframe
`e2b2de84b7752f3ef5495b6352ddd8731ef759c3` and Sheprd
`a8bed7188e08e8df20232374c8edc20204060f48`.

Start in the benchmark repository root. The driver checks the Simple source
pins or bundle layout and probes the private helper for Lumen before it starts
Xvfb. Development builds give diagnostic numbers.

```sh
test_dir="$PWD/crates/moonframe-app/tests/first_paint"
export MF=/path/to/moonframe-with-974 S=/path/to/sheprd CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
python3 -B "$MF/scripts/release/check_moltis.py" --pins || exit 1
(cd "$MF" && cargo build --locked --offline --bin moonframe -p moonframe-app \
   --no-default-features --features gpui,studio,chat,boards,mcp-servers,markdown,prose,fs,storage,projects,profiler,accounts,msgvault,shared)
(cd "$S" && cargo build --locked --offline --bin sheprd -p sheprd-gpui --no-default-features)
(cd "$S" && cargo build --locked --offline --bin sheprd-acp -p sheprd-acp --features lumen-local)
export PAINT_DIR=$(mktemp -d /tmp/paint.XXXXXX)
for transport in sse websocket; do
    for app in simple sheprd; do
        bash "$test_dir/run.sh" "$app" --transport "$transport" || exit 1
    done
done
python3 -B "$test_dir/analyze.py" "$PAINT_DIR"/r.*/evidence
```

PAINT_DIR must be private and short enough for Unix socket paths. Each run
creates a new output directory and removes the disposable app state at exit.
The fixture uses no API key. It provisions the custom endpoint on 127.0.0.1
through the real private settings pipe. The app and its children run with a
cleared environment, a filesystem allowlist, TCP connects restricted to the
server's random port, and IP datagram sockets denied. These checks are
defense in depth. Use only the private synthetic workspace.

The default SSE fixture serves Chat Completions. The WebSocket fixture
uses the helper's tune operation for Responses with explicit WebSocket
transport. It only accepts inference through a WebSocket upgrade on
`/v1/responses` and a streaming `response.create` message. A fallback to
HTTP inference cannot pass. The tool arguments arrive in two separate
WebSocket frames. Both fixtures expose HTTP model discovery.

## Standalone Simple on Linux

Use `bundle DIR` to test an unpacked Linux Simple distribution containing
a Lumen-enabled helper. The driver runs `bin/moonframe-simple` in place
without linking an app or providing a profile override to the GUI. It
uses the embedded helper for setup and puts failing substitutes for both
helper names first on PATH. While the server holds the first request,
the driver checks that a descendant running `moltis-worker` has the same
executable as `share/moonframe-simple/sheprd-acp`. The sandbox grants read
access to the bundle instead of the source checkout.

For a development bundle, keep `test_dir`, `MF` and `S` from the matching
builds above. Package from the **#974 checkout** with the wasm32-wasip2 target
installed. Older packaging scripts ignore `MOONFRAME_REQUIRE_LUMEN`.

```sh
cd "$MF" || exit 1
python3 -B scripts/release/check_moltis.py --pins || exit 1
export PAINT_DIR=$(mktemp -d /tmp/paint.XXXXXX)
export MOONFRAME_USER="$PAINT_DIR/user"
export MOONFRAME_BINARY="$MF/target/debug/moonframe"
export SHEPRD_ACP="$S/target/debug/sheprd-acp"
export MOONFRAME_REQUIRE_LUMEN=1
mkdir "$MOONFRAME_USER"
"$MOONFRAME_BINARY" --user "$MOONFRAME_USER" app link "$MF/apps/simple" --yes
mkdir "$PAINT_DIR/dist" "$PAINT_DIR/unpacked"
DIST="$PAINT_DIR/dist" scripts/bundle-app.sh "$PAINT_DIR/package" simple || exit 1
(cd "$PAINT_DIR/dist" && sha256sum --check SHA256SUMS &&
    tar xzf Simple-*.tar.gz -C "$PAINT_DIR/unpacked") || exit 1
for transport in sse websocket; do
    bash "$test_dir/run.sh" bundle "$PAINT_DIR/unpacked/Simple" --transport "$transport" --pairs 1 || exit 1
done
python3 -B "$test_dir/analyze.py" "$PAINT_DIR"/r.*/evidence
```

The opt-in packaging check runs the embedded helper with an empty home and
checks its agent inventory and Simple settings. It also checks the staged
Models page and chat provider. The release entry point
`scripts/release/package-apps.sh` additionally checks the client and protocol
Git pins in both Cargo files before downloading the published helper.
Use `python3 -B scripts/release/check_moltis.py --pins` for that check alone.
Matching revisions do not prove wire compatibility. Repeat the rendering
test on the actual candidate archive. The result covers the tested build only.

## Reading the result

- The server sends a single text delta and withholds every subsequent
  event until a screenshot proves the word is visible. It checks that the
  client connection is still open. The first screenshot precedes any tool
  call. The driver clicks the single-use permission for a fixture file and
  verifies the call ID and file contents in the next request. The second screenshot precedes
  the reply suffix and the stream terminator.
- The observer saves root-window pixels when XDamage reports a change.
  OCR finds a unique word and its box. The driver looks back through the
  timestamped captures for the first identical glyph rectangle since send.
  A pre-existing matching rectangle or expired history fails the check.
  Timing uses CLOCK_MONOTONIC immediately before the write and immediately
  after XGetImage returns. OCR and writing PNG files happen later. The
  result includes transport, queuing, rendering and display readback. It is
  an upper bound on first visible text at the sampled location. XDamage
  can coalesce updates. There is no physical scanout or input latency test.
- The first five turns delay the first delta by 0, 50, 100, 150 and 200 ms
  respectively after receiving the request. Those waits are excluded from
  the latency measurement. This phase sweep can expose batching. Each point
  is one observation. Repeat fresh runs before interpreting percentiles.
- Cancel after reading the next marker and require the connection to close
  at the server without a completion event. The cancellation measurement includes
  synthesizing the keypress. Each new prompt carries a unique identifier.
  A retry of the cancelled request fails the recovery check.
- Count Vulkan queue present attempts using a test-only loader layer in the
  disposable profile. Observe the focused window, move input focus away, and
  unmap it and let it settle. Count from the first hidden marker through
  the rest of the hidden stream. Remap and require the hidden
  marker to be visible. This measures an unmapped top-level X11 window.
  A tab behind another tab in a mapped window requires a separate test.
  The optional Simple frame log reports cumulative draws at approximately
  250 ms intervals, so its sample windows differ from the present counter.
  A visible caret or animation can keep a focused window drawing.

For linked development runs, override the executables with MOONFRAME_BIN, SHEPRD_BIN and ACP_BIN if
Cargo writes elsewhere. The wrapper copies the binaries into a private
bin folder so both UIs select the same helper as provider setup. It saves
their identities in binaries.sha256. The optional --pairs N selects the
first N delays. Run `python3 analyze.py "$PAINT_DIR"/r.*/evidence` to
check the order and timing of the gates, permission evidence, cancellation,
recovery and zero presents during unmapped streaming. Each run keeps exact source
copies beside its evidence. Do not compare samples from different build
profiles, drivers, window sizes or levels of host contention.

Run the driver regression tests without opening a window with
`python3 -B -m unittest discover -s "$test_dir"`. These include malformed
evidence checks with both normal and optimized Python.
