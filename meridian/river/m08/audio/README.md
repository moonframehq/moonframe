# Meridian M08 · Tidal Light on PipeWire

Run from the repository root with Docker and a **new** output directory.

```sh
sh meridian/river/m08/audio/run.sh /tmp/meridian-audio-01
```

The runner uses the River lab's pinned Alpine image, rolling edge packages
(see `packages.txt`) and up to two CPUs. It copies four source files, detaches
the container from the bridge after setup and runs as an unprivileged user
with a fresh home, runtime and D-Bus session. No bind mounts, devices, host
sockets or display. WirePlumber manages links with hardware monitors disabled.
Use the runner only. The Python entry point expects this disposable environment.

## What a pass means

- The lab compiles the constants and pure `recording()` from
  [M07](../../src/bin/sleeve/player.rs). The WAV is 192,000 unsigned mono
  frames at 8 kHz. Unit tests cover wrong and short signals, ambiguous
  targets, registry updates, removal and disconnect.
- A private PipeWire server runs at 8 kHz. A native `pw-cat` recorder targets
  only the null sink's monitor. The reader validates the streaming AU header
  and converts big-endian PCM16 to native byte order. Before connection and again after connection,
  2,048 frames must be silent and the playback node absent.
- Only Play starts `pw-cat` with the selected object serial and automatic
  fallback, movement and reconnection disabled. The test requires active
  player → sink → monitor links and finds 20 consecutive triangle periods
  (1,600 frames) in one second of signed 16-bit monitor output, allowing
  arbitrary start phase and two quantization levels of error per sample.
- The driver destroys the first sink during playback. The route watches
  registry removal and server EOF via `pw-dump -m`, invalidates the connection,
  stops the player and rejects stale Play. The replacement has the same name
  and a different serial. During the next playback the driver stops PipeWire,
  then starts a fresh server and policy manager. Both replacements repeat
  the silence checks, explicit connect and Play. Each Play begins at frame zero.

Inspect `events.jsonl` for the WAV hash, serials, sample offsets and loss
events. Compare the matching graph snapshots (`.json`) and raw mono captures
(`.s16`, native endian). Missing tools, incompatible M07 source, ambiguous
devices, unexpected audio, missing links, stale playback or timeout fail the
run. Setup allows 240 seconds for packages, the guest command 90 seconds,
the scenario 60 seconds and individual loss waits five seconds. On failure
the runner tries to copy partial evidence and removes its own container.

This standalone worker exercises a real virtual audio route. It changes no
UI or existing hot path, so there is no frame benchmark or screenshot.
It leaves the silent M07 tests intact. It does not exercise the shelf grant,
GTK controls, seek/resume, a login session, audible output, physical hotplug
or end-to-end latency. The silence windows and matched excerpt do not prove
uninterrupted delivery of the entire WAV.
