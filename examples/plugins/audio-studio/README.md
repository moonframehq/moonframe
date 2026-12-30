# Audio Studio for Simple

Enable **Audio Studio** in **Plugins…**, then select it in the activity bar.
The bundled plugin is off by default. Its activity ID is `audio-studio`.
With the plugin enabled, `simple://app/audio-studio` opens it. The host
needs the native `audio` feature.

## Record and edit

- Press **Record** to use the system input. To choose a microphone first,
  open the input menu. The menu refreshes the device list on demand.
  Allow microphone access if the system asks.
- Watch the time, channel levels and held peak in dBFS. Use **Stop** to
  finish. Switching activities, hiding the kept window or expanding the
  chat over the studio also stops recording and playback. Returning never
  starts a device.
- Click the waveform to position the playhead or drag across it to select.
  Use the zoom controls or the wheel for finer edits. Drag the overview to
  move the zoomed area. **Play** auditions the selection or plays from
  the cursor, starting over at the end. **Loop** repeats that range.
- **Record** replaces a selection or overwrites from the playhead. Use
  **Go to end** to append. **Crop** keeps the selection and **Delete**
  removes it. **Undo** and **Redo** include completed takes.
- **Open WAV** asks before replacing unsaved edits. **Save WAV** always
  asks for a destination. Keep the `.wav` suffix. The provider supports
  mono and stereo, 16/24-bit PCM and 32-bit float WAV. The input limit
  is 256 MiB and the buffer holds up to 67,108,864 samples across channels
  (about 11 min 39 s at 48 kHz stereo). History has a separate sample limit.

There is one in-memory document per running provider. It survives switching
activities. Save before quitting, disabling the plugin or replacing the
document. Another Simple window can take over the idle document by opening
Audio Studio. Only the current window can control a running transport.

## Access and lifecycle

The [provider manifest](providers/audio/provider.toml) starts `provider:audio`
on demand and lists only `audio-studio#shown`. Simple reserves that instance
for the shell. The mod is guarded, saves no state and offers no agent API.
Only the current Record button carries the message that requests capture.
Opening the studio sends `subscribe` and does no device discovery or recording.

- `picker_only = true` uses host grants from `app:pick` for the requesting
  instance. Open checks the canonical path. Each save consumes a matching
  one-use confirmation and writes atomically. No folders are preauthorized.
- `stop_on_hide = true` lets the mounted presence component release its
  window with `stop`, even while a stream is starting. As a fallback for
  a lost window, live private snapshots request a `visible` response after
  one second. Without a response the provider stops at the first tick
  after three seconds. Idle transport has no scheduled ticks.
- The public `app.audio` contains only availability, transport state and
  optional owner. Private `event = "audio"` messages carry waveform peaks,
  meters, devices and the filename to the requesting window. The activity
  keeps these out of saved state, chat, topics and generated windows.
  Audio samples stay in the native provider until saved.

## Simulated tests

The plugin test host and core integration tests inject snapshots and picker
answers. The native tests use fake streams and temporary WAVs.

```sh
MOONFRAME=target/debug/moonframe just test-plugins audio-studio
cargo test --release --locked -p moonframe-core --lib -- simple_audio::
cargo test --release --locked -p moonframe-core --lib -- simple_audio:: --ignored --nocapture
cargo test --release --locked -p moonframe-audio --lib
```
