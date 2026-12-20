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

## Keyboard

Use Command on macOS or Control on Linux as the modifier.

| With modifier | Action |
| --- | --- |
| Up / Down | Select previous / next Cabinet row |
| D / Enter | Stage / play selection |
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

Run `progress_view_bench -- --ignored --nocapture` as the test filter and
arguments to time 500 progress messages through Luau. Set `WORKBENCH_BASELINE`
to a trusted earlier copy of this example's main.luau for a paired run.
These timings exclude GPU presentation and audio.
