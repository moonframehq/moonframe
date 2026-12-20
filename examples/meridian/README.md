# Meridian · Low Tide

A single GPUI window contains two independent, live workspaces. The example
host registers the native `meridian` provider. Launch it from the repository
root with M01 (`meridian-layout`), Desktop 13 (`DesktopRuntime`) and Desktop
15 (`LocalComponent`) present.

```sh
cargo run --locked -p moonframe-app --example meridian --no-default-features --features gpui,desktop -- --no-user
```

## Try it

1. Select Lagoon in Artwork. Inspect the print with the magnifier and edit
   Press notes. Drag the Artwork tab across the sleeve. Click either window
   to bring it forward. The yellow tab indicates focus.
2. Grab the striped grip or empty space along Low Tide's top edge. Pull
   down, reverse direction and release. Below half height the screen returns.
   At or beyond half height Field recordings comes forward. Escape cancels.
3. Click **Split** or press Cmd+K (Ctrl+K outside macOS) to hold both
   screens open. The rear screen is interactive above the divider. Choose
   Gulls, click its envelope to seek, then press Play to use the system audio
   output. Pause resumes from the same place. Changing clips stops playback.
4. Click **Cycle** or press Cmd+J (Ctrl+J outside macOS), including while
   editing a note. Edit Session log. Cycle again to find the same press notes,
   print, zoom and window locations. **Arrange** restores the initial layout
   of both screens without clearing edits or playback.

Use a desktop-sized viewport, ideally 1180 × 780 or larger. Small viewports
clip the composition. `MERIDIAN_START=studio` or `MERIDIAN_START=split`
starts in the corresponding live layout.

## Carry a recording

Use Cmd on macOS and Ctrl elsewhere for these shortcuts.

1. **Launch** (Cmd+L) lists six live windows. Click one or use Cmd+1 through
   Cmd+6 directly. An explicit launch brings its screen forward and raises
   that window. Escape closes the menu without changing the active screen.
2. From Low Tide, press Cmd+K. Select Gulls in Clips, choose **To shelf**
   (Cmd+Shift+S) and dismiss the shelf with Escape. Select Undertow. The
   shelf badge still counts Gulls. Staging the same clip twice keeps one entry.
3. Press Cmd+3 to work on Press notes. Open **Shelf** (Cmd+B) and choose
   **Load & pin** beside Gulls. This replaces the recorder's current audio
   with the selected WAV at zero, paused. Play is always a separate action.
   The × beside a shelf item removes the reference. A copy already loaded
   stays in the recorder.
4. Play or pause in Artwork, click the teal strip to seek, then split again
   to compare the Studio playhead. Both views operate one deck. **Pin in
   Artwork** in Studio connects the current deck without loading a shelf
   item or starting playback. Minus collapses the controls. Expand shows
   the latest state. The mount's × disconnects it and leaves Studio running.
5. Quit with the controls pinned and reopen. **Connect** creates a fresh
   view of the newly started recorder. The shelf starts empty. To carry a
   particular recording again, stage and load it again.

## Restart Studio in place

1. Load and pin Gulls as above. Press Play in Artwork, move a window, select
   a proof and edit Press notes. Leave the insertion point in the note.
2. Choose **Launch → Restart Studio** or press **Cmd+Shift+R** on macOS
   (**Ctrl+Shift+R** elsewhere). The recorder stops. Its shelf entries
   disappear and the pinned slot shows **Connect**. Keep typing. Both
   drafts, the selected proof, zoom, window positions, split and focus stay
   in this session.
3. **Connect** creates a new view of Breakwater at zero. Nothing plays
   until you press Play. To use Gulls again, stage a fresh reference and
   choose **Load & pin**. To remove the disconnected slot, click ×.
4. If Studio cannot start, Artwork stays editable. Use **Restart Studio**
   again from Launch, the offline recorder or its pinned slot to retry.

[Launcher](../../docs/screenshots/meridian/launcher.png) ·
[Connected](../../docs/screenshots/meridian/mounted.png) ·
[After restart](../../docs/screenshots/meridian/restart.png)

## Scope and implementation

M01 supplies the rects, clipping, stacking, focus and half-height release.
Split holds an M01 drag at 47% until dismissed or grabbed again. The keyed
front edge stays mounted through a full pull. A thin strip remains inside
the viewport to keep receiving pointer events. Window drags use absolute
displacement from the initial press, so they cannot accumulate rounding
errors. GPUI clips the screen containing each full-size window. The native
provider resolves presses against the translated M01 stack. Luau retains
both drafts and the selected proof independently of which nodes are mounted.

The prints and wallpapers are original procedural artwork. The clip names
represent three 16-second synthesized studies in memory. The plot is an
envelope guide. Play opens the real system output on the provider thread.
Only active playback requests ticks. When neither transport is exposed,
playback continues without publishing progress to the shell. The worker
clips each transport to its screen and subtracts every higher window.
Multiple windows can hide the strip together. Even a one-pixel gap makes
it visible again.

One native worker owns a session-local `DesktopRuntime`. Artwork and Studio
are separate bundled, trusted in-process registrations. Studio registers
the recordings as a `ShelfOwner` on the runtime shelf. Staging shares only
a reference. **Load & pin** selects the live Artwork receiver and calls
`offer_checked` for its `artwork.load-recording` command. Artwork redeems
one bounded WAV, checks the decoded format and returns the samples for
the shared recorder. No path, reader, grant or audio buffer travels through
Luau. The example uses synthetic audio and a single trusted shell. It
does not record a microphone, launch external processes or manage Wayland
clients.

Connecting explicitly grants `studio.connect-recorder` to a short-lived
client. Studio creates a `LocalComponent<TransportCommand>` bound to
Artwork's instance. Restart revokes the mount, drops the playing deck,
stops Studio's runtime instance and unregisters its shelf owner. The
replacement gets fresh object IDs and a fresh command target. The shell
and worker reject delayed Studio callbacks by instance ID. If shelf
registration fails, the worker stops the partial replacement. Artwork's
registration and the session layout remain live.

The worker accepts Pause, Resume, Seek and Stop only for a visible,
current mount. During uninterrupted
playback each progress tick advances the delivered component sequence
while the buttons retain their one-use sequence. A click must match that
exact button sequence. The worker dispatches it against the latest delivery
and the component consumes that revision before applying the command.
Transport changes, completion and failure refresh the buttons. A collapsed
view skips intermediate updates. Collapse, full occlusion and switching
away retire the button ticket immediately, even when paused. Showing an
unchanged deck presents a fresh ticket with the last delivered audio state.
Closing revokes the binding.

Only an inert slot marker is written under `dev.moonframe.meridian` in
the user's application data directory. Set `MERIDIAN_DATA_DIR` to an
absolute private directory to isolate a run. If a private folder cannot
be established, changes remain in memory. Drafts, shelf entries, playback
state, mount IDs and permissions never enter the marker. Offscreen capture
skips preference reads and writes.

## Verification

```sh
just types examples/meridian
cargo test --locked -p moonframe-app --example meridian --no-default-features --features gpui,desktop
cargo test --locked -p moonframe-app --example meridian --no-default-features --features gpui,desktop -- --ignored --nocapture --test-threads=1
```

Tests read the real shell tree, dispatch its pointer, input and key bindings,
and deliver provider messages in process. Audio tests supply a fake output.
Restart tests keep a pre-restart export and unused grants, replay captured
callbacks, count stream stops and force a shelf registration conflict.
The restart benchmark measures 300 warm keyboard replacements with a
connected strip in split view, excluding the explicit reconnect between runs.
The drag benchmark measures 300 warm pointer updates through core dispatch,
layout, publication and Luau tree construction. The mounted progress benchmark
advances a fake playhead for 300 warm ticks per case. It counts publications
and includes shell tree construction when the worker requests a redraw.
All three exclude scheduling, GPUI paint, GPU presentation and device latency.

A paired debug run on the same Mac before and after the progress and
occlusion fixes measured the following. Times are milliseconds.

| Case | Publications before → after | p50 before → after | p95 before → after | p99 before → after |
| --- | --- | --- | --- | --- |
| Mounted strip visible | 300 → 300 | 1.888 → 2.169 | 2.108 → 2.409 | 2.238 → 2.512 |
| Covered by Sleeve and Press notes | 300 → 0 | 1.865 → 0.0024 | 1.975 → 0.0025 | 2.078 → 0.0026 |
| Pull-down drag | uncounted | 3.537 → 3.587 | 3.918 → 3.946 | 4.056 → 4.149 |

No measured step exceeded 8.33 ms in either run.

A separate pair isolating ticket retirement on hide measured visible progress
p95 at 2.134 → 2.385 ms and drag p95 at 3.745 → 4.021 ms. Fully covered
progress stayed at zero publications and 2.417 µs p95. The paused regression
delivers captured Seek clicks after collapse and after joint occlusion,
without advancing audio. A separate 4,096-layout sweep checks strip exposure
against M01 hit tests at individual pixels.

To capture the native scene without showing a window, build with capture
support and keep both the absolute output path and the variant size argument.

```sh
cargo build --locked -p moonframe-app --example meridian --no-default-features --features gpui,desktop,moonframe/capture
dir="$(mktemp -d)"
for mode in art split studio launcher shelf mounted restart; do
  MERIDIAN_START="$mode" MOONFRAME_CAPTURE="$dir/$mode.png" \
    "${CARGO_TARGET_DIR:-target}/debug/examples/meridian" --no-user --background --variant-size 1180x780
done
echo "$dir"
```

The extra capture modes open Launch, stage Gulls in a split, load it
into the Artwork strip or restart Studio after loading it with Press notes
focused. They run only with `MOONFRAME_CAPTURE` set and never issue Play.
