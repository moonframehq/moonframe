# Listening Room

Run this opt-in Moonframe example from the repository root on macOS or Linux with a working GPUI build and system audio.

```sh
cargo run --locked -p moonframe-app --example desktop_workbench --no-default-features --features gpui,desktop
```

Only this binary installs the native workbench and session providers. The launcher prints the folder Cabinet watches. The first launch creates two quiet, 24-second synthetic WAV files and a text file there. Put your own WAV files alongside them. Nothing plays until you ask.

1. Edit **Listening notes** and leave it unsaved.
2. In Cabinet select **Pacific.wav**, then **Play with Player**. This stages the recording and invokes the registered Player. **Stage** alone just adds a reference.
3. Select **Breakwater.wav**. Pacific continues. Pause beside the note, seek with the Player slider, then resume from either view. Both views control one child. Stop before starting another recording.
4. On the shelf, **Add to note** checks the reference and appends the current recording name as plain text. **Remove** forgets the reference and leaves the file alone. Replacing a staged file invalidates the old item. Remove it and select the new version to use it.
5. Quit and relaunch with the same data folder. The draft returns silently. Save writes **Listening notes.md**. **Check File** detects external edits. Resolve conflicts with the file version, your version or a copy at **Listening notes copy.md**. The shelf and audio operation end with the session.

## Search this room

Choose **Search** in Cabinet or press **Command F** on macOS or **Ctrl F**
on Linux. Type a name or source. Use **↑ / ↓** and **Enter**, or click
a result. **Esc** or a click outside closes search. Open it from the notes
editor with the shortcut to return to the same draft and caret.

1. Stage **Pacific.wav**, then search for **Pacific**. Select the Cabinet
   result to reveal the file or the Shared shelf result to select its reference.
2. Search **Player** to highlight the player panel. **Play with Player**
   shows where to start a preview. Playback still requires a separate action.
3. With search open, move a staged file out of Recordings. Its Cabinet
   and shelf hits disappear when Cabinet publishes the change. The old
   shelf card remains available for removal.

The worker uses `DesktopSearch` for installed apps and active shelf objects.
It combines those hits with Cabinet's authorized listing and the enabled
Play button using `search_projection`. Cabinet supplies the same first 128
entries visible in this room. Search skips blank labels, control characters
and labels over 128 bytes. Up to 64 results appear for a single-line query
of at most 256 bytes. Notes, file contents and paths stay out of search.

Cabinet, directory and shelf changes invalidate the page. Only an open
panel requests fresh results. Activation consumes the current page token,
rechecks the original runtime hit, Cabinet revision and WAV stamp or
enabled command generation as applicable, and returns a navigation target.
Search issues no grants. It leaves playback and pending layout decisions
alone.

## Take the controls with you

During playback choose **Detach** beside Notes. The strip moves to its own
window. Pause there, scrub in the main Player, then resume in the small
window. **Hide** suspends updates to the strip until **Show** catches up.
Use **Reattach** in either window, **Close** or the system close button to
return the controls to Notes. Playback continues. Only the main Player can
stop the preview. When playback ends the extra window closes.

The host mounts a v1 local transport for the controls mod with just pause,
resume and seek. It checks the window origin, sender, operation, fresh mount
ID, version and rendered revision. A click stays valid while only the playing
position advances. The first accepted command from either window consumes
all outstanding clicks on those frames. A playback state change, hide/show,
reload or close also invalidates them. The host passes the exact current
sequence to the local component. The mod never gets a path, shelf grant,
device handle or child process control. Explicit Hide suppresses progress
delivery. OS occlusion is separate. No placement or grant is saved.

The workbench uses `Peer::play_controlled_with_seek_acks` with its bundled
child. The child marks the result of each successful seek in socket order,
including a seek to the current frame. Progress ticks, pause and resume
never count as seek replies. A failed write releases only its reservation.
A decoder or device error ends the operation and revokes its controls.
Existing `play_controlled` callers keep their original wire format.

While seeks are pending, the main slider can queue absolute targets. Both
windows reject relative steps based on the old position. The main window
tracks the number of acknowledged seeks with each position. The detached
view receives fresh command authority only after the last reply. Playback
ticks alone still let you click a displayed control once.

Reloading the UI keeps the controls window attached to the same playback
operation. The host verifies the open window ticket and next reload generation,
revokes the old mount and issues a new ID under the same command policy.
Paused views get a snapshot immediately. Hidden views get only the information
needed to request **Show**. Old messages cannot operate the replacement mount.
Restoring saved state never initiates this handshake.

## Review Cabinet while writing

Start Pacific, detach its controls and pause. Click in Listening notes and
type a line. Keep the insertion point there. In the main window use
Command + Shift on macOS or Control + Shift on Linux with each letter below.
The header also has buttons for each available step.

1. **E** explains why Cabinet uses roomy 40 px rows. **R** previews 28 px
   rows on the current recordings. **N** declines and returns to 40 px.
2. Press **E**, **R**, then **Y** to apply. Wait for **Compact verified**.
3. Seek five seconds in Player or the detached controls and type more.
   With the main window active, **R** previews undo. **N** keeps compact
   rows. **R** then **Y** restores the original spacing.
4. Check **Undo verified**, the newer text, selection and Player position.
   Resume in the same detached controls. The layout resets on relaunch.

![Reviewing compact rows alongside an edited draft and paused track](../../docs/screenshots/desktop-workbench/17-review.png)

### What approval changes

Only Cabinet's row height in this running project. The Rust host owns the
buttons, shortcuts, pending decision and one layout undo receipt. The
`room_layout` provider publishes display data and ignores all messages.
Preview draws the alternate height without changing the committed setting.
The review accepts no paths, source, arbitrary sizes, URLs or remote
commands. It has no disk publisher. The launcher's profile staging, Notes
draft recovery and explicit Save remain separate. Use the bundled shell in
one main window with a trusted local profile. This example does not defend
against replacement of the host or deceptive overlays by local code.

The host checks the staged shell path, loaded generation, current proposal,
layout revision and the requested heights of all live rows. A decision is
single-use. A reload during review requires a fresh preview. Cabinet needs
at least one listed file to verify the layout. The post-change check reads
the new Luau view tree after the host strip receives updated props. It
cannot attest to OS presentation. If the provider restarts during the
check, **Check rows** retries verification. If it fails after publication,
check the rows before acting again. An applied change retains its undo.
Only the Cabinet `UndoHistory` moves. No workspace snapshot is replayed.

## Keyboard

Use Command on macOS or Control on Linux as the modifier.

| With modifier | Action |
| --- | --- |
| F | Search Listening Room |
| Up / Down | Select previous / next Cabinet row |
| D / Enter | Stage / play selection |
| Shift E / Shift R | Explain Cabinet / preview compact rows or undo |
| Shift N / Shift Y | Close or decline / approve the displayed preview |
| Shift D | Detach or reattach controls |
| Shift H | Hide or show the detached transport |
| Shift P | Pause or resume in either window |
| Shift Left / Right | Seek five seconds |
| Period | Stop |
| J | Cycle shelf selection |
| Shift Enter / Shift I | Play shelf item / add its name to Notes |
| Shift Backspace | Remove shelf item |
| S | Save note |

In the detached window, Left and Right seek five seconds and Escape closes the controls. The host opens the window only on request. Native input and system bindings may consume shortcuts while editing.

## Storage and limits

The default data directory is `moonframe-desktop-workbench` in macOS Application Support or Linux XDG data home. Set `MOONFRAME_WORKBENCH_DIR` to a dedicated private directory to isolate recordings, draft files, the session checkpoint and generated app profile. The launcher replaces its generated profile under `apps/desktop-workbench`. Use a separate folder per running copy. These local files are unencrypted.

Cabinet shows the first 128 entries of one watched folder. Only regular WAV rows with a complete listing stamp can be staged. Names must meet desktop shelf label limits. The shelf holds up to 16 items. This example has one trusted Player receiver. It fails closed without a unique match. The worker uses `DesktopRuntime` and `offer_checked` before invoking, and `WavOffer::listed` checks the native path and Cabinet stamp before the bounded snapshot. Symlinks are refused. Metadata checks cannot guarantee consistency against concurrent in-place writes. A successfully transferred snapshot plays independently of the source. The child receives bytes over a private Unix socket pair. This is process isolation, with no additional OS sandbox.

## Isolated verification

```sh
cargo test --locked -p moonframe-app --example desktop_workbench --no-default-features --features gpui,desktop
```

Tests drive a real Luau workspace, watched temporary folder, native providers, runtime, separate Player process and WAV decoder. The child entry point is ignored as a standalone test and invoked by its parents. A silent clock replaces the hardware device. For an interactive silent session, prefix the launch command with `MOONFRAME_WORKBENCH_SILENT=1`. Add `-- --user /absolute/private/user` to isolate the user configuration too.

For a native offscreen PNG on a capture-capable host, run

```sh
WORKBENCH_SHOT="$PWD/workbench.png" cargo test --locked -p moonframe-app --example desktop_workbench --no-default-features --features gpui,desktop,capture cabinet_player_and_draft
```

GPUI mounts the same view under its capture shell, omitting shell-only metadata. It replays messages from the integration test and checks the rendered state against the running workspace. This covers the app content without OS window chrome, physical keyboard dispatch or audible output.

For both live views at the same paused position, set `CONTROLS_SHOTS` to
an existing directory and run the capture command above with the filter
`live_controls`. The test feeds each real view its current in-memory state
under a capture-only initializer. It checks keyboard mappings, window
requests and close callbacks in the workspace. It does not open OS windows.

For the review image, set `REVIEW_SHOT` to an output PNG and use the
`review_cabinet_while_typing_and_seeking` filter with the capture build.
The test supplies live state and the current provider projection under
the capture entry's own key. The headless entry omits shell metadata
and the native header buttons, which `render_entry` cannot register.
The header keeps the space for the native strip. The test checks all
three rows, Player and the draft at 1040 × 656 and 1280 × 720 during
explanation and preview. A separate GPUI
test exercises a native shortcut and click with a focused handle. Verify physical
keyboard, cursor, IME and pointer behavior in a normal window.

Run `progress_view_bench -- --ignored --nocapture` as the test filter and
arguments to time 500 progress messages through Luau. Set `WORKBENCH_BASELINE`
to a trusted earlier copy of this example's main.luau for a paired run.
These timings exclude GPU presentation and audio.

Run `search_round_trip_bench -- --ignored --nocapture` with the same test
command to measure p50, p95 and p99 for query changes through the worker,
Luau update and view. It adds 120 entries to a temporary Cabinet and
alternates broad, narrow, application and empty-result queries. It runs
headlessly and includes test harness dispatch, without GPU presentation.

With the `capture` feature enabled, run
`search_field_stays_put_as_the_page_shrinks -- --ignored --nocapture`
to check the search input position and seven-row limit at 1040 × 656
and 1440 × 1000. This uses the headless renderer and saves no images.
