# Meridian · Low Tide

A single GPUI window contains two independent, live workspaces. The example
host registers the native `meridian` provider. Launch it from the repository
root with M01 (`meridian-layout`) present.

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
Only active playback requests ticks. With the recorder hidden, playback
continues and progress updates stay out of the UI. No microphone, external
files, persistence, compositor or cross-screen transfer is involved.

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
for mode in art split studio; do
  MERIDIAN_START="$mode" MOONFRAME_CAPTURE="$dir/$mode.png" \
    "${CARGO_TARGET_DIR:-target}/debug/examples/meridian" --no-user --background --variant-size 1180x780
done
echo "$dir"
```
