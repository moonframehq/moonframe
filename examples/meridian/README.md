# Meridian · Low Tide

A single GPUI window contains two independent, live workspaces. The example
host registers the native `meridian` provider. Launch it from the repository
root with M01 (`meridian-layout`) and Desktop 15 (`LocalComponent`) present.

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
playback continues without publishing progress to the shell.

Studio registers a `ShelfOwner` on a session-local Moonframe `Shelf`. The
shell sees item IDs and labels. Loading calls `ExportRegistry::export_from_shelf`
on the native worker, revalidates the staged identity and decodes one bounded
float WAV. No path, reader, permit or audio buffer travels through Luau.
This example uses synthetic audio and a single trusted shell. It does not
record a microphone, launch external processes or manage Wayland clients.

The Artwork strip uses Desktop 15's `LocalComponent<TransportCommand>`.
The worker binds the shell to the v1 projection and accepts Pause, Resume,
Seek and Stop only for a visible, current mount and sequence. A collapsed
view skips intermediate updates. Closing revokes the binding. No new host
API or WIT interface is required.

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
cargo test --locked -p moonframe-app --example meridian --no-default-features --features gpui,desktop -- --ignored --nocapture
```

Tests read the real shell tree, dispatch its pointer, input and key bindings,
and deliver provider messages in process. Audio tests supply a fake output.
The timing case measures 300 warm pointer updates through core dispatch,
layout, publication and Luau tree construction. It excludes thread scheduling,
GPUI paint, GPU presentation and device latency.

To capture the native scene without showing a window, build with capture
support and keep both the absolute output path and the variant size argument.

```sh
cargo build --locked -p moonframe-app --example meridian --no-default-features --features gpui,desktop,moonframe/capture
dir="$(mktemp -d)"
for mode in art split studio launcher shelf mounted; do
  MERIDIAN_START="$mode" MOONFRAME_CAPTURE="$dir/$mode.png" \
    "${CARGO_TARGET_DIR:-target}/debug/examples/meridian" --no-user --background --variant-size 1180x780
done
echo "$dir"
```


The extra capture modes open Launch, stage Gulls in a split, or load it
into the Artwork strip with Press notes active. They run only with
`MOONFRAME_CAPTURE` set and never issue Play.
