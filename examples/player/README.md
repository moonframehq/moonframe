# Player and Cabinet

Link both profiles once from the repository root. Set the Player binding
to the trusted Player directory in each terminal you use to launch an app.

```sh
cargo run --locked -p moonframe-app -- app link examples/player
cargo run --locked -p moonframe-app -- app link examples/cabinet
export MOONFRAME_DESKTOP_PLAYER="$PWD/examples/player"
```

## Drop a recording into Player

On macOS or a Wayland desktop, open Player in its own GPUI window.

```sh
cargo run --locked -p moonframe-app --features desktop -- --profile player
```

Drag one local WAV file from your file manager into the Player window.
Playback starts when you drop the file. Choose **Stop** or press **Esc**
while the file loads or plays. A rejected second drop leaves the original
recording and its Stop control in place. When playback finishes, drop another
recording to start a new preview.

![Dragging a WAV from Finder onto Player on macOS](../../docs/screenshots/player-file-drop.png)

The native host receives the file and reads a bounded snapshot. The Luau
window receives playback status and an operation handle. If the host lacks
native drop support or the explicit Player binding, the window shows
instructions for using Cabinet instead.

## Play a selection from Cabinet

For a cross-app drop, leave Player open and start Cabinet in a second
terminal. Drag a WAV onto the highlighted area. GPUI supports normal file
drags on macOS and Wayland. In Rune on macOS, hold **Option–Command**
before dragging out of Cabinet. This keeps ordinary and Option-only moves
and copies within Cabinet. To run Player with Rune, use the Rune command
below with `--profile player`. The pinned Rune backend does not support
native file drags on Wayland. There, use GPUI for dragging or invoke the
command directly.

Open Cabinet with the same trusted Player binding. Choose either renderer.

```sh
cargo run --locked -p moonframe-app --features desktop -- --profile cabinet
cargo run --locked -p moonframe-app --no-default-features --features rune,desktop -- --profile cabinet
```

Select a single WAV. Choose **Play with Player** from Actions & Tools, use
Option-Command-P on macOS or Ctrl-Alt-P elsewhere, or press the browser button.
Cabinet shows the bundled `player-transport` controls above the file list.
Pause, resume, drag the playhead, step by five seconds or stop the preview.
Choose **Detach** to open a second view of the same stream. Try pausing in
the floating window and seeking in Cabinet. Both views show the same time.

![Cabinet and the detached controls paused at 2:34](../../docs/screenshots/desktop-cabinet-transport.png)

**Hide** pauses updates to one view. **Show** restores its current position.
Closing the controls window leaves playback running. Changing the selection
keeps the original recording playing. Ordinary **Open** keeps its existing
behavior.

Player also has a **Detach** button when a dropped recording is playing.

![Player and the detached controls paused at 1:33.5](../../docs/screenshots/desktop-transport.png)

These macOS captures use a synthetic WAV and simulated audio output.

## Boundaries

The Player root declares one command. On startup, the host checks the
declaration and binds the trusted implementation for that run. Restart to
change the binding. Unset `MOONFRAME_DESKTOP_PLAYER` to disable the integration.
Cabinet and Player can run independently. Each host starts a headless copy
of its own executable to play a single snapshot. The helper opens no
capture device and has the same OS permissions as the launcher.

A stale selection, a symlink in any path component, a changed file or a
second concurrent request fails before a new stream starts. The helper
exits after playback or on parent disconnect. If the result is unknown
after a disconnect, check playback before trying again. The host never
replays the request automatically.

## Verify

```sh
cargo test --locked -p moonframe-core --test player_drop
cargo test --locked -p moonframe-app --no-default-features --features gpui,desktop --bin moonframe desktop::tests
cargo test --locked -p moonframe-app -p moonframe-rune --no-default-features --features moonframe-app/rune,moonframe-app/desktop desktop::tests
```

The core tests exercise the Player profile with synthetic host replies.
The process tests exercise the real socket and synthetic PCM on a fake
device. For manual checks, drag a WAV over Player and leave without dropping
it. Playback should stay idle. Drop it, check audible output and try Stop.
Then keep an unsaved recording open and play another WAV from Cabinet using
the keyboard. Check focus, selection, undo and recording state, then disable
the integration and verify ordinary Open.
