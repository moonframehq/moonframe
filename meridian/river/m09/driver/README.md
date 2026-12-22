# M09 QEMU verification

From `meridian/river/m09`, use Python 3 and `qemu-system-aarch64` on PATH.
The image directory must contain `Image` and `initramfs.gz`. Give each run
a **new** evidence directory under an existing parent.

```sh
# Apple Silicon with HVF
python3 driver/boot.py image-out evidence-hvf
# Explicit software emulation with a Cortex-A72, including on non-Apple hosts
python3 driver/boot.py image-out evidence-tcg --accel tcg
# Manual session with a visible QEMU window
python3 driver/boot.py image-out evidence-manual --interactive
```

The runner boots directly into RAM with a virtual GPU, keyboard and tablet.
It supplies no host devices, shared directories, disks or network interfaces.
QMP uses a Unix socket in a private temporary directory under `/tmp`.

The headless run waits for `M09 READY`, saves `ready.png`, types `meridian`
and Enter, waits for `M09 INPUT`, and saves `input.png`. Both 1280×720 frames
must show blue `#204080` at x=320 and green `#207050` at x=960, each at
y=360 and 540. The runner retries until the right-hand Console shows both
the typed echo and a separate reply on the next line. Only then does it
type `quit` and Enter and require `M09 POWEROFF` and exit 0.

The display check uses M09's 13×26 terminal cells starting at x=664. It
looks for new light strokes on green at y=310–335 (echo, skipping the
first letter under the original cursor) and y=336–361 (the two words
`Meridian received` and their separating space). This checks text placement
without OCR or a screenshot hash. If the font, padding or banner changes,
review those regions against the captures in `../screenshots/`.

Success markers must occupy exact LF or CRLF lines, once each in order.
Input and poweroff markers must begin after the driver sends the matching
Enter event. A partial line at exit cannot confirm success. Failure
diagnostics still count even if the last newline is missing.

Allow 120 seconds for HVF or 360 for TCG. Each capture retries unexpected
frames for up to 20 seconds. On failure inspect `serial.log`, `qemu.log`,
completed PNGs and any remaining PPM dump. A serial `M09 FAIL` ends either mode.

`--interactive` adds `meridian.interactive=1` and leaves input and shutdown
to you. It keeps logs without automated screenshots, marker requirements or
a deadline. A successful manual exit does not certify the automated sequence.

Run the standard-library tests without QEMU or a guest image using
`python3 -m unittest discover -s driver -p test_driver.py`.
