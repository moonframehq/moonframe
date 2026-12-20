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

## M07 · Make a sleeve without opening a menu

![Carrying Gulls with Press notes focused](../../docs/screenshots/meridian/carry.png)

Use Cmd on macOS and Ctrl elsewhere.

1. Press **Cmd+3**, type in Press notes and press **Cmd+K**. The focused
   note moves into the visible slice while Split is open. Click Gulls in
   Clips or press **Cmd+Shift+C** to cycle the selected recording.
2. Drag the yellow **Drag Gulls.wav** handle across the divider. Hover
   over **Play**, press **Escape**, then release. The targets disappear.
   The note, split, shelf and deck stay as they were. Releasing outside
   both targets also cancels.
3. Drag again and release on **Play**. Artwork loads Gulls and pins the
   recorder. Playback starts once. **Pin paused** instead loads at zero
   without playing. Continue typing, then close Split to return the note
   to its original position. Moving the note yourself replaces that position.
4. Repeat by keyboard in Split. **Cmd+Shift+D** picks up the selection.
   Escape cancels. Pick it up again, then use **Cmd+Shift+I** to pin
   paused or **Cmd+Shift+P** to pin and play. These actions also work
   from the note field. The two targets accept a click after keyboard pickup.
5. Choose a print, move a panel, edit both notes, then quit during playback.
   Reopen to find the print, zoom, clip selection, drafts, moved panels and
   screen arrangement. The recorder waits at zero. Choose **Connect** to
   bind the saved slot to the new Studio. Press Play separately.

The keyed handle uses GPUI pointer capture. The worker computes the release
from the initial Clips position and absolute travel. It publishes a move
only when the highlighted target changes. A drop consumes the gesture
before calling the runtime. A transient shelf item goes through the same
checked WAV receiver as Load & pin and is removed even on import failure.
Existing shelf entries stay untouched. Studio caches each immutable
synthesized WAV on first resolution until replacement. Every import still
requires a fresh one-use grant and a bounded decode.

## Desktop 19 · Keyboard-only sleeve

For a repeatable run, use a fresh private project folder and the default
1180 × 780 window. Keep the same folder for the reopen check.

```sh
export MERIDIAN_DATA_DIR="$(mktemp -d)"
export CARGO_BUILD_JOBS=3 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo run --offline --locked -p moonframe-app --example meridian --no-default-features --features gpui,desktop -- --no-user
```

Use **Cmd** on macOS or **Ctrl** elsewhere. In the numbered steps **⇧F**
means **Cmd+Shift+F** or **Ctrl+Shift+F**. Escape is always unmodified.
Wait for each change to appear, especially the first WAV import.

1. Press **Cmd+3**. Type a line in Press notes, press Return and commit
   some text with your IME. Press **Cmd+7** twice for Lagoon, then **Cmd+8**
   to toggle inspection. Type again at the same insertion point.
2. Press **Cmd+K** to split. **Cmd+L** shows the windows and Recorder
   shortcuts. Escape dismisses Launch. **⇧C** selects Gulls. **⇧D** picks it
   up. Escape cancels the pickup, keeping both screens and the editor open.
3. Press **⇧D**, **⇧I**. Artwork pins Gulls paused at zero. Press **⇧D**,
   **⇧P** to load and play it once. Another **⇧P** does nothing.
4. Press **⇧N** to pause in Studio. **⇧F** advances Artwork by one second,
   **⇧G** advances Studio by one more. Both times should agree. **⇧B**
   steps back in Artwork. **⇧H** hides the strip. **⇧J** now does nothing.
   **⇧T** steps back in Studio. **⇧H** shows the updated time in Artwork.
5. Add to the note. **⇧J** resumes in Artwork. **⇧R** restarts Studio.
   Playback stops and the slot asks to Connect. **⇧J** cannot grant access.
   **⇧M** explicitly reconnects Breakwater at zero, still silent. Type more.
6. Press **⇧J**, then **⇧A** to stop and rewind. Close Split with **Cmd+K**.
   Quit and repeat the launch command with the same environment. Verify the
   proof and draft survived, the slot is disconnected and playback is silent.
   Use **Cmd+3**, **⇧M** and **⇧J** to play again. **⇧O** removes the slot
   without stopping Studio. **Cmd+4**, **⇧N** pauses it. **⇧M** from Studio
   can also pin the current deck directly.

The shell and both note editors share the shortcut definitions. Plain typing,
arrows, Return, clipboard commands and undo stay with the editor. An idle
field leaves Escape free. During Split, pickup, a menu or a notice it is also
a Meridian cancellation key. Test native candidate dismissal, selection and
caret position in the VM. The existing Cmd+K Split binding takes precedence
over Moonframe’s Cmd+K Cmd+T theme chord in this example.

The direct transfer needs no shelf menu. Shelf item loading/removal and
free placement still use the pointer. The keyboard drop targets and enabled
Recorder menu rows expose named click actions. Pointer-only surfaces such as
the waveform have descriptive names in the tree but no native slider role.
The in-process tests match the rendered input chords, use `Input::message`
with the current draft or the shell key resolver, and dispatch through Luau
and the native desk. They check requested focus, committed Unicode text,
stale command rejection and fake audio starts. OS key delivery, live marked
text, VoiceOver output and physical playback require a real window.

## Carry a recording on the shelf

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
   recording to Artwork again, use a fresh drag or shelf item.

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

### Project storage

Use an absolute private `MERIDIAN_DATA_DIR` to isolate a project. The default
is `dev.moonframe.meridian` under the user's application data directory.
The provider binds each live registration to its own `AppSessions` and
revisioned `SessionFile`. Artwork also owns the front screen and Split
choice. Moved panels are fitted to the logical viewport. The default layout
remains responsive. Focus and stacking order start fresh.

Each note change goes to that owner's separate private `FileDrafts` store
(up to 64 KiB of UTF-8 per note). These local files are unencrypted. Use one
running instance per directory. If private storage is unavailable, edits
stay in memory. A damaged checkpoint leaves that owner in memory and
does not prevent the other owner from restoring. The slot marker remains
compatible with M06. No checkpoint includes draft text, playback commands,
shelf entries, imported samples, mount bindings or grants. The restore host
declines all document and provider requests. Only the bundled synthetic
studies can be selected. Capture skips project reads and writes.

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
The carry benchmark alternates between the two targets for 300 warm
moves. The release benchmark measures one first Play drop and 100 repeated
drops of the same selection, including WAV import and fake output startup.
These in-memory CPU measurements exclude scheduling, GPUI paint, GPU
presentation, storage and device latency.

### Desktop 19 CPU results

Same Mac, offline debug test profile with debug symbols disabled, M07
`f99b57826` → keyboard changes. Times are milliseconds. The baseline had
large timing outliers, so differences in the tails are inconclusive.

| Case | p50 | p95 | p99 | Over 8.33 ms |
| --- | --- | --- | --- | --- |
| Pull-down | 3.596 → 3.663 | 10.030 → 3.894 | 34.080 → 4.069 | 17 → 0 |
| Visible progress | 2.171 → 2.026 | 2.884 → 2.244 | 18.938 → 2.373 | 8 → 0 |
| Covered progress | 0.0023 → 0.0022 | 0.0024 → 0.0023 | 0.0025 → 0.0023 | 0 → 0 |
| Change drop target | 3.881 → 4.117 | 21.058 → 4.480 | 45.663 → 4.591 | 32 → 0 |
| Studio restart | 7.319 → 7.050 | 8.196 → 7.625 | 35.069 → 7.779 | 12 → 0 |
| Play release | 29.673 → 29.233 | 37.417 → 29.985 | 43.223 → 30.432 | 100 → 100 |

Covered ticks published zero updates in both runs. First Play took
87.34 → 80.35 ms. WAV import runs on the provider worker.

### M07 CPU results

Offline debug builds on the same Mac, before M07 and after M07. Times
are milliseconds. Misses count samples over 8.33 ms.

| Case | p50 | p95 | p99 | Misses |
| --- | --- | --- | --- | --- |
| Pull-down | 3.505 → 3.625 | 3.894 → 4.224 | 4.126 → 7.014 | 0 → 2 |
| Visible progress | 2.157 → 2.190 | 2.369 → 2.730 | 2.504 → 5.441 | 0 → 0 |
| Studio restart | 6.938 → 7.200 | 7.734 → 7.959 | 8.171 → 11.117 | 1 → 5 |
| Change drop target | 3.999 | 5.872 | 7.308 | 0 |
| Play release, before → after WAV caching | 78.225 → 29.661 | 80.780 → 32.043 | 81.520 → 38.055 | 100 → 100 |

Fully covered progress published zero updates in both builds. The first
Play release took 85.56 ms after caching. Import still exceeds a frame
budget on the worker. These numbers cannot establish actual presentation
timing, hardware input latency or audible output.

### Earlier measurements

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
for mode in art split studio launcher shelf mounted restart carry; do
  MERIDIAN_START="$mode" MOONFRAME_CAPTURE="$dir/$mode.png" \
    "${CARGO_TARGET_DIR:-target}/debug/examples/meridian" --no-user --background --variant-size 1180x780
done
echo "$dir"
```

The extra capture modes open Launch, stage Gulls in a split, load it
into the Artwork strip or restart Studio after loading it with Press notes
focused. Carry shows keyboard pickup in Split. They run only with `MOONFRAME_CAPTURE` set and never issue Play.
