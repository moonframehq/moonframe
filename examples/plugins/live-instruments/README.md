# Live Instruments

In Simple, enable **Live Instruments** in **Settings → Plugins**, open the
activity and press **Start**. The activity id is `live-instruments`.
For a checkout, link the package with
`moonframe --profile simple mod link examples/plugins/live-instruments`.

The engine needs Python 3.8 or newer on macOS or Linux. It uses only the
standard library. If Python is unavailable, install it on the app's PATH
and reload the plugin. The activity shows the provider's startup status.

## Inspect a signal

The test card combines 75% colour bars, two moving sweeps and a greyscale
staircase. Drag **Exposure** from 0.25× to 2×. Click the value to reset it.
**Applied** follows the engine's last measurement. **At ceiling** counts
the fraction of cells with at least one channel at 255. **Mean luma** uses
Rec. 709 weights on RGB codes.

- **Waveform** switches between a channel parade and an overlay. Each trace
  shows the minimum and maximum for a vertical band in each column.
- **Histogram** shows RGB cell counts in 32 bins on log or linear scales.
- **Vectorscope** plots Cb and Cr from each cell. Overlapping dots are expected.
- **Source fps** measures output since Start. **Missed** counts engine deadlines
  skipped. Native video also reports displayed fps, skipped frames and frame age
  in milliseconds at handoff to the screen.

The engine adapts [Framebench's motion and timing](../../framebench/engine/engine.py)
and [Lightbox's measurements](../../lightbox/providers/scanner/engine.py).
It measures all 32 × 5 equal-area cells after applying gain and clipping.
On macOS it expands these cells to 640 × 360 RGBA8 in a fresh shared-memory
ring at 24 fps. Hosts built with `video` on macOS can display that surface.
The portable preview paints exactly the cell colours in one paths element.
Readings and portable previews update at 8 Hz. Without a ring, the source
also runs at 8 fps. The scopes describe the indicated frame before any
display colour management.

## Lifecycle and privacy

The guarded activity makes no engine request until Start. The on-demand
process runs a fixed script in isolated Python mode. It accepts Start and
bounded gain from the exact shown activity. Its session component confirms
layout and sends Stop on removal. Stop releases the ring and leaves the
process blocked on stdin. Closing stdin exits. A covered pane may remain
mounted, so the engine also stops after 750 ms without a new layout
acknowledgement. Press Start again after returning or a long UI stall.

The engine has no inputs for devices, files, commands or URLs. It opens no
camera or network connection. It saves no session or pictures. The synthetic
measurements are ordinary provider data and may be visible to other views.

## Reuse in a Simple window

```luau
local instruments = use "live-instruments"

return mod {
    view = function()
        return instruments {
            source = "Reference strip", width = 420,
            reading = {
                frame = 1, width = 2, height = 1, samples = 2, exposure = 1,
                preview = { { "#101010", "#e0e0e0" } },
                tones = { { 1, 1 }, { 1, 1 }, { 1, 1 } },
                scope = { 0, 0, 0, 0 },
            },
        }
    end,
}
```

This controlled view needs no plugin or instance id. Replace `reading` to
refresh it. The `source` string is a label. A host with its own video can
pass a built `ui.video` element as `video` and its viewer readings as
`stats = { fps, skipped, latency }`. The activity provides a `provenance`
badge for measured data. Other callers get **Supplied data** by default.
Omit both reading and video for **Unavailable**.

The snapshot fields are optional. `preview` takes rectangular rows of RGB
hex colours, up to 32 rows and 480 cells. `tones` holds three count arrays
with 2–256 bins each. `waveform` holds three arrays of up to eight
`{ low, high }` bands each, with matching normalised arrays up to 128
columns. `scope` holds up to 480 flat Cb, Cr pairs in −1…1. `luma` and
`clipped` are fractions. `fps`, `rate` and `late` carry source telemetry.
Missing or invalid series show no readings.

With `controls = true`, handle local `{ instrument = "exposure", value }`,
`{ instrument = "parade" }` and `{ instrument = "linear" }` messages and
pass back `exposure`, `parade` and `linear`. The caller applies gain and
returns new measurements. The component never forwards a command to a provider.

## Checks from the repository root

```sh
python3 -I -B examples/plugins/live-instruments/tests/test_engine.py
just types apps/simple
env MOONFRAME=target/debug/moonframe just test-plugins live-instruments
cargo test --release --locked -p moonframe-core --lib -- simple_instruments::
cargo test --release --locked -p moonframe-core --lib -- simple_instruments::frame_cost --ignored --nocapture
```
