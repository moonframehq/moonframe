# Meridian on nested River

This Linux test window manager uses the first logical output. By default it
tiles one screen (M03). Pass `--screens` for two live screens (M04).
See [pulling a screen](#pulling-a-screen) for controls and known limitations.
Pass `--studio-smoke` for the [M06 process isolation test](#studio-process-isolation).
Pass `--screens --sleeve` for the [M07 record sleeve](#record-sleeve).
The standalone Cargo workspace uses `meridian-layout`, `moonframe-core` and
`moonframe-desktop`.
All Wayland dependencies are Linux-only and local to this workspace. Moonframe
does not start River or link this binary.

For a standalone ARM64 guest, see the [M09 terminal lab](m09/README.md)
or the [M10 desktop with a persistent home](m10/README.md). The desktop
also runs [M11 Tasks](m11/README.md), a bundled Moonframe Luau app.
[M12 Convert and Tally](m12/README.md) share a single GTK renderer for
Moonframe panels, text, inputs and buttons. [M13](m13/README.md) moves
Tasks onto that renderer and saves Tasks and Tally independently.
[M14](m14/README.md) adds a bundled app catalog, Split and grouped Tally saves.
[M15](m15/README.md) adds two workspaces, keyboard switching and launcher search.

## Run the test

From the checkout root with Docker running and an unused destination path:

```sh
sh meridian/river/docker-smoke.sh /tmp/meridian-m06-results
```

The runner copies the root Cargo manifest, portable layout, core and desktop
crates, Luau declarations and River client into a disposable container. It leaves the checkout unchanged.

The runner uses a pinned Alpine base image, installs the packages listed in
[docker-smoke.sh](docker-smoke.sh) inside the container and runs the build and
session as an unprivileged user. It needs registry, Alpine edge and crates.io
access during setup. Edge rolls forward, so keep the generated `packages.txt`
when comparing runs. If River 0.5.2-r0 ages out of edge, supply a mirror of
the matching packages or revalidate the version and protocol before updating
the recipe. The runner mounts no host paths, display sockets or devices.
It uses a fresh `meridian-m06-<pid>` container and removes it on exit.

On Linux with those tools already installed, and Rust 1.100 or newer,
run these commands from `meridian/river`.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
binary="${CARGO_TARGET_DIR:-target}/debug/meridian-river"
python3 smoke.py "$binary" /tmp/meridian-m03-session
sh build-pointer.sh
python3 smoke.py "$binary" /tmp/meridian-m04-foot foot
python3 smoke.py "$binary" /tmp/meridian-m04-gtk gtk
python3 smoke.py "$binary" /tmp/meridian-m06-isolation isolation
python3 smoke.py "$binary" /tmp/meridian-m07-sleeve sleeve
```

Use a new evidence directory each time. The Python harness creates its own
0700 runtime and home, discards the ambient display and session environment,
starts headless Weston with the kiosk shell and pixman, then forces River's
Wayland backend and pixman with Xwayland disabled. Only River connects to the
parent. The harness opens the new River socket and passes the connected Unix
stream to the WM on stdin. The WM never discovers a display on its own.
Run the harness directly, without a desktop startup file or a River init script.

## Protocol and policy

The vendored MIT XML is the unmodified
[River v0.5.2 protocol](https://codeberg.org/river/river/src/tag/v0.5.2/protocol/river-window-management-v1.xml).
Verify it from this folder with:

```sh
curl -fsSL https://codeberg.org/river/river/raw/tag/v0.5.2/protocol/river-window-management-v1.xml | cmp - river-window-management-v1.xml
```

SHA-256 is `2e53b284c06b710e980eeed9d4ad77fbd1eb9ffdebb23ef5b8394933037d7739`.
The protocol name ends in v1. The manager interface version in this release
is **6**. The generated client negotiates 2 through 6 because clipping needs
version 2. The smoke test checks the release and live version 6 binding.
River Classic has no compatible manager global.

* On first manage, advertise empty capabilities for each window. The WM
  does not implement maximize, minimize, fullscreen or the window menu.
  The smoke test checks the capability arrays received by both clients.
* During manage, propose equal columns in creation order. Use M01 for
  translated geometry, clipping, stacking and focus. New windows and seat
  interactions request focus. Studio mode leaves the current client focused
  on new maps and still honors seat interactions. After close, restore the top surviving window.
* During render, position and show windows only after River reports their
  actual dimensions. Clip relative to the window. A terminal can round to
  whole cells, so a proposed tile and its contents can differ in size.
* After the last close and empty render, send `stop`, dispatch until
  `finished`, then destroy the objects. Never request `exit_session`.
  The harness terminates its own child groups and removes the private runtime
  on success, timeout, exception or handled termination.

## Single-screen evidence

The Docker result has `packages.txt` and a `session/` directory. Start with
`wm.log` and `pair.png`. The Python test checks the following independently:

- A plain launch without a socket fails. A second connected WM receives
  `unavailable` while the first remains active (see `probe.log`).
- Grim captures the nested output before mapping, after one and two maps,
  after closing the second client and after the last unmap. Pillow checks
  the two column samples against the clients' distinct backgrounds and the
  original empty output.
- wtype sends real Wayland virtual keyboard events only to the private River
  socket. Each foot terminal runs a line reader. The two `.input` files must
  contain exactly the intended lines, including restored focus on terminal
  one. Client traces must show keyboard entry and xdg-toplevel destruction.
- The ordered manager trace must show proposals, focus, manage/render
  boundaries, both maps and closes, cleared focus and the stop handshake.

Observed on Linux arm64 with Weston 16.0.0, River 0.5.2, wlroots 0.20.2
and foot 1.28.0 (selected lines from the real run):

```text
bound river_window_manager_v1 version=6
output size=1280x720
map id=1 at=0,0 actual=1278x696 clip=1280x720
focus id=2
update id=1 at=0,0 actual=634x696 clip=640x720
map id=2 at=640,0 actual=634x696 clip=640x720
closed id=2 mapped=true
focus id=1
update id=1 at=0,0 actual=1278x696 clip=1280x720
closed id=1 mapped=true
focus cleared
manage_finish windows=0
render_finish windows=0
stop
finished
```

This exercises a single output and shared focus across seats. It does not
validate hardware presentation timing, hotplug, pointer gestures, independent
multi-seat focus, popups, fullscreen, drag and drop or the pull-down shell.

## Single-screen captures

These are the inner 1280 × 720 output from the Linux arm64 smoke run.
Each client echoes what its keyboard received. The first terminal regains
focus and gets the whole output when the second exits.

![Two mapped clients](../../docs/screenshots/meridian-river/pair.png)
![Input returned to the first client](../../docs/screenshots/meridian-river/restored.png)

## Pulling a screen

Use the same isolated supervisor and pass `--screens` to the WM on its
connected socket. The smoke uses a virtual pointer on headless Weston.
For hands-on testing in a private nested session with a pointer and keyboard,
open two clients. The first goes on Desk, the second behind it on Studio.
Further windows tile on the less populated screen, with ties going to Desk.
A new window behind a fully covered screen cannot take keyboard focus.
Closing the last window on a screen removes that screen.

- Hold the middle button anywhere and move down. Reverse to move back up.
  River reports cumulative logical movement. M01 clamps it and snaps back
  on release below half height, or rotates at half height and above.
- To cancel even past halfway, release at least 96 logical pixels left of
  where you pressed. To leave a partial opening, release at least 96 pixels
  right of the press. Start near the middle to leave room on either side.
- While parked, click either screen to focus it, type or drag between apps.
  Middle-drag again to adjust the existing offset, cancel or complete the turn.
  Middle paste is reserved only while both screens are populated.
- River removes pointer focus during an operation. Parking ends that operation
  and keeps M01's partial drag. A changed logical output rectangle, loss of
  the operating seat or removal of a participating screen cancels motion.

Only the WM negotiates the binding. The clients keep their original surfaces.
During motion the adapter uses M01's back-to-front views and sends node
positions and window-local clips together in the render sequence. It hides
fully covered windows because a zero-size clip turns clipping off. Moving the
seam does not renegotiate client dimensions. River routes actual surface hits
and sends window interactions to the WM for focus. This preserves client input
regions, cell rounding and surface-specific grabs.

## Live evidence and limits

The Docker command above runs all four sessions. Compare `foot/wm.log` with
`foot/Artwork.log` and `foot/Studio.log`. The driver sends real
`zwlr_virtual_pointer_v1` events. Keep a keyboard attached in headless tests.
With only the virtual pointer after wtype exited, River 0.5.2 delivered the
middle press to foot instead of matching the binding.

**Terminals and subsurfaces.** Inspect `down.png`, `reverse.png` and
`cancel.png`, then `pull.png`. At y=311 the exposed terminal is green.
At y=312 the translated foot title bar starts and its blue content follows
at y=338. The trace includes foot's synchronized subsurfaces. The test
checks a real click and keyboard line in Studio, promotes it, then closes
it mid-operation and verifies the surviving terminal receives input.
This covers foot's decorations. Arbitrary out-of-bounds child trees remain
untested.

![Click and keyboard input on the exposed terminal](../../docs/screenshots/meridian-river/pull.png)

**Scale and drag target.** The GTK run uses wlr-randr to set 2× on the
1280 × 720 output. The WM receives 640 × 360 and parks at logical y=156.
Click Studio first, then left-drag into Artwork. The two GTK processes
exchange `Nightfall` via a Wayland data-device text offer. Physical
(240, 490) lands at Artwork-local (120, 89). See `gtk/Artwork.log` for
the drop and `gtk/Studio.log` for the source. This exercises text between
clients at integer scale. File transfer, fractional scale, multiple outputs,
independent seat focus and dragging during a WM grab remain outside this test.

![GTK text drop at twice the logical resolution](../../docs/screenshots/meridian-river/drop.png)

**First drag on an unfocused source.** In the GTK scenario remove the
first left click and focus wait after `point(160, 120)`. On GTK 3.24.52
the initial button press had serial 34, keyboard entry had serial 36,
and GTK used 36 for `start_drag`. River cancelled that offer. Clicking to
focus before the drag produced the matching press serial and a successful
drop. Compare serials within one run, as they vary. The WM has no request
to rewrite a client's drag serial.

**Popups can escape.** Right-click Studio at physical (180, 260) while
parked. The grabbed xdg-popup extends below y=312. Clicking (250, 342)
activates Properties in Studio over the blue Artwork area. The test checks
this limitation in both pixels and the client log. River 0.5.2 exposes no
separate popup node or clip to this WM. The seam cannot serve as an input
isolation boundary. Recheck this case when changing compositor versions.

![Studio popup crossing into Artwork](../../docs/screenshots/meridian-river/popup.png)

**Fullscreen.** Press F in the focused Artwork GTK fixture. The client trace
shows `set_fullscreen`, the WM logs the declined request and the same client
still moves and clips. The WM advertises no fullscreen capability and never
grants the request. River's `fullscreen` ignores position and clipping, as
specified in the vendored XML. Supporting true fullscreen would require a
separate mode that suspends pulls.

## Studio process isolation

Run the Docker command above, or the `isolation` command after building the
pointer helper. The latter needs Linux with `/proc`, Python pidfd support,
`/usr/bin/python3` and GTK 3. Look in `isolation/` under the Docker results.
The driver fails if any of the following checks fail.

1. The first window is a blue foot terminal called Artwork. It deliberately
   advertises `studio` as its Wayland app ID. A separate green GTK Studio
   validates two frames of a synthetic WAV delivered through a checked
   Moonframe shelf offer. See `approved.png` and `wm.log`.
2. The harness pins Studio with a pidfd and checks the WM parent and process
   group before SIGSTOP. While Linux reports it stopped, a click on Artwork
   must produce a fresh River interaction, focus and render sequence. The
   terminal must accept a line while Studio remains stopped. See `blocked.png`.
3. SIGKILL causes the worker to revoke Studio's registration and reap the
   child. A second **unused** grant stays alive in the test through replacement.
   The original offer must disappear, fresh requests to its target must fail
   stale, and a late stop for its instance must leave the replacement alive.
   The new instance must reject a request without a new grant. See `wm.log`
   and the purple receiver in `restarted.png`.
4. Artwork keeps keyboard focus through both maps. The harness then clicks
   the replacement and types Q to close it. Artwork fills the output again
   (`survivor.png`). Check `Artwork.input` for the exact sequence of lines
   before, during and after the failure, after closing Studio and at exit.

[First preview](screenshots/approved.png) · [Replacement awaiting approval](screenshots/restarted.png)

**Trust and lifetime.** Only the explicit `--studio-smoke` mode starts a
worker. The first window event signals it once, regardless of metadata.
The worker owns one `DesktopRuntime` and launches the embedded [GTK
receiver](studio.py) with a fixed interpreter, isolated Python imports,
a cleared environment and the display path from the connected WM socket.
The host pairs a fixed manifest with the child it spawned. Neither a Wayland
app ID, title, reported PID nor a client-provided command can select a
trusted process. A private socketpair carries a ready byte, the one fixed
46-byte preview and its acknowledgement. There is no listening control
socket. The smoke flag authorizes only this fixture's first preview and
pending grant. No registry handle or path to a recording goes to GTK.

All process waits and runtime calls occur off the dispatch thread. Handshake
and preview I/O have timeouts. The worker sleeps on disconnect or shutdown,
restarts once on abnormal exit after preview, and stops on normal close.
A failed handshake or invalid acknowledgement fails closed. After a disconnect on Linux, the worker waits
up to one second on the child pidfd and shutdown socket. A child that
doesn't exit is killed and reaped without replacement. The WM joins
the worker after dispatch ends. Ordinary and `--screens` sessions launch
no provider. The fixture assumes a private test runtime and trusted bundled
code. It does not sandbox hostile processes running as the same Unix user.

**Scope.** This is a separate nested Wayland session using the shared Rust
desktop contracts. Cabinet is an in-memory shelf owner. Studio decodes the
clip without audio output. Artwork is an ordinary terminal. There is no GPUI
connection, shared GPUI registry, interactive grant prompt, cross-screen
workflow or login-session integration. On Unix, `cargo test --locked`
exercises the worker with real headless child processes and the receiver's WAV
decoder. Only the nested run tests River focus, pixels and keyboard delivery.

## Record sleeve

The last Docker case uses the same nested Weston, River, M01 layout and M04
pointer helper. For a local Linux run use the commands above, including
`cargo build` for both binaries and `sh build-pointer.sh`. Keep the same
`CARGO_TARGET_DIR` for the build and smoke. The pointer helper lives at
`${CARGO_TARGET_DIR:-target}/pointer`, one level above the debug binaries.
Core builds Luau
with a C++ compiler and generates its icon table from `src/node/icons.txt`.
Run `cargo test --locked --bin sleeve` to exercise the two apps and runtime
without a display.

[The host](src/bin/sleeve.rs) runs two independent `moonframe_core::Workspace`
instances on a worker outside the WM. Each loads its own Luau entry point
([Studio](apps/studio/main.luau), [Artwork](apps/artwork/main.luau)).
[The adapter](sleeve.py) draws their panel text, buttons and input in separate
GTK 3 processes. It uses a fixed layout for this 1280 × 720 lab. Button events
resolve against the current view before dispatch. The host pairs each private
pipe with its own process. The third client is unmodified foot. In this mode
new windows preserve keyboard focus and the exposed Studio strip takes pointer
input while typing stays in the front tile.

[The driver](sleeve_smoke.py) checks the following sequence. Look in the
`sleeve/` evidence folder for `host.log` and `wm.log` from the first session,
`restored.log` and `second-wm.log` from the second, and `Console.input` for
the independent terminal input.

1. Park the front screen at 232 px, type in foot, click the sleeve note and
   type. Choose Tidal Light. Drag the waveform over the cover and back off
   before releasing. Repeat and release on the cover. Check two Wayland
   `start_drag` calls, one destination receipt and one verified start.
   Continue typing without clicking the editor again.
2. The only drag format is `application/x-meridian-recording`. The payload is
   an opaque selection ID. A matched drop redeems it through
   `DesktopRuntime::offer_checked` for Studio's Play command. The player opens
   only `audio/wav`, verifies the full synthetic RIFF and samples, and exports
   `player.transport`. Artwork receives a separately authorized mount. No
   path, WAV or registry object goes to GTK. A duplicate invocation must return
   the same operation and a fresh request without a grant must fail.
3. Pause in Artwork, seek in Studio, preview and approve moving the sun,
   seek again, type and undo only the layout. Hide the Artwork controls,
   resume and seek in Studio, show them again, close and remount. The hidden
   mount receives no adapter updates during those commands. The driver checks
   delivered views, not compositor frame counts.
4. Change the note externally. Check file exposes Reload and Keep both.
   Keep both saves the draft separately via `Document::save_as`. Verify
   both files. Kill the supervised Studio GTK child, retire its VM, runtime
   instance and export, check stale and fresh requests, and type in foot.
5. Restart the WM, worker and clients on the same nested River. Reopen the
   bound note and check its revision and Cabinet selection against the typed
   `SessionFile` checkpoint. Require a fresh drop for playback.
6. After the restore capture, reload a conflicting edit and check two further
   external updates. Compare the GTK entry with the Luau field even when
   both checks say Current. Stop the worker briefly, queue a refresh and a
   keystroke, then resume it. Check the newer text survives the delayed
   response. Repeat Keep both on the copy and verify `copy-2.txt`.

**Recovery.** The adapter tracks document updates separately from the number
of local edits acknowledged by the worker. Keep both assigns a new bound
destination on each attempt and never replaces an occupied file. Save failed
leaves the draft and conflict choices available. Copy only means the file
was saved but its session checkpoint could not be updated. Each successful
checkpoint records the new copy and advances the expected session revision.

**Keep both works before playback.** Before the first accepted drop the
checkpoint contains the note reference and no recording selection. Restart
reopens the saved draft with Choose in Studio and Drop recording in Artwork.
There is no drag ticket or playback grant. Choose and drop a recording to
link it. The next Keep both also saves that selection. Restoring a linked
sleeve still requires a fresh drop to start playback.

Studio has one restart whether the worker first sees a failed draw or the
end of its input pipe. Each launch has a distinct ID so delayed messages
and exits from the retired child cannot affect its replacement.
`cargo test --locked --bin sleeve` exercises both the broken pipe race and
repeated saves, including restoration from a numbered copy.

**Linux run.** The original five steps passed after correcting the pointer
helper path in the lab. The run verified cancellation followed by one WAV
start, linked controls, layout undo, both copies of the note, Studio
replacement and silent restore. Compare `cancelled.png` with `linked.png`,
`review.png` with `conflict.png`, and `replacement.png` with `restored.png`.
The external edit remains in `original.txt` and the draft in `copy.txt`.

**Limits.** This is one trusted recording and two bundled apps. The fake sink
checks sample identity and addresses frames on seek. It has no audio device
or advancing wall clock. Detachment mounts controls in Artwork. There is no
floating third player window. The host shares one worker for the two VMs.
Killing a renderer exercises replacement of its owner, while the separate
M06 case tests a blocked provider. Placement follows creation order and the
driver repeats the pull on restart. There is no general window restoration,
keyboard-only screen pull, login integration or sandbox against other code
running under the lab user. The evidence uses synthetic notes throughout.
Only the nested run can establish real input delivery, rendering and drag
behavior. It provides no hardware pacing or audible playback evidence.

## Measuring the adapter

Run `python3 smoke.py "$binary" /tmp/meridian-focus bench` after building
the pointer helper. Use the same harness with each binary, fresh paths and
the same machine. It alternates 100 real clicks between two tiled terminals
in the original single-screen mode. The `foot` scenario measures 100 pointer
deltas separately. Both report p50/p95/p99 and counts over 8.33 ms using
wayland-client debug timestamps from the incoming interaction or delta to
the outgoing render_finish request. This includes protocol sequencing and
trace overhead. Samples are spaced to separate events. They measure neither
input-to-display latency nor sustained frame rate. The nested pixman run
provides no hardware presentation or idle power measurements.
