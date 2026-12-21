# Meridian M12 · One renderer, two Luau apps

![Convert, Tally and Tasks tiled with the launcher](screenshots/all.png)

[Convert](../apps/convert/main.luau) and [Tally](../apps/tally/main.luau)
are ordinary Moonframe panels. Each app runs in its own Workspace process
and GTK 3 Wayland client. Both clients use the same renderer and worker
binaries. Neither needs app-specific GTK widgets or Rust event handlers.

## Try it

Use the [M10 prerequisites](../m10/README.md#build-and-try). From the checkout root
with Docker and QEMU installed, build a new ARM64 image and run the two-boot test.

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh --desktop "$work/image"
python3 -B meridian/river/m12/demo.py "$work/image" "$work/proof"
```

For interactive use, choose a private home location as described in M10.
Add `--accel tcg` for software emulation on hosts without Apple Silicon HVF.

```sh
python3 -B meridian/river/m10/desktop.py "$work/image" "$work/session" \
    --interactive --home "$work/home"
```

- **C** opens Convert. Enter **12** to see **7.46 mi**. Reverse keeps
  the entered number and swaps the units. Temperature and weight also
  accept signed decimals. The input range is −99999 through 99999.
- Click the launcher and press **A** for Tally. **Space** adds one while
  Add has focus. Count by 1, 5 or 10. Undo restores up to 64 changes,
  including resets. Counts stay between zero and 999999.
- Click a window to focus it. **Tab** moves between controls. **Esc**
  closes a window. Current images save Tally's count and step
  alongside Notes and Tasks. Convert and undo history are temporary. **Q** in the launcher exits after all apps close.

![Both panels running independently](screenshots/pair.png)

## Scope

The [worker](../src/bin/ui/README.md) accepts the Luau entries in the
[M14 catalog](../m14/README.md).
Each update produces a bounded JSON scene with a revision, labels, styles
and opaque control targets. The [renderer](view/README.md) keeps native
entry and button widgets across updates. Only the worker knows the Luau
messages, and it rechecks the revision and enabled control on each event.
Pipe reads, writes and process cleanup run off the GTK thread.

Supported nodes are a titled panel with rows, columns, text, dividers,
controlled single-line inputs and message buttons. Keep layout and control
identity stable across edits. The protocol projects named styles and
does not attempt full Moonframe layout fidelity. [Tasks](../m13/README.md)
now shares the renderer and adds checkbox and submission support. All apps are trusted and share
one guest user. The guest image supplies the bundled apps.

## Verification

The desktop build runs [worker checks](check_apps.py) as the guest user
before packaging. They verify the conversions, invalid numbers, disabled
actions, undo, step changes and app allowlist. The QEMU test retains M11's
Notes, Files and Tasks checks and compares both panels' result areas across
two boots, including Tally's restored count, at 1280 × 720. On the second boot
it uses the virtual pointer to open both panels and Tasks, checks the
three-window limit and shutdown veto, then closes two clients and reverses
the conversion in the surviving window. Look in `second/all.png` and
`second/reverse.png` under the evidence directory.

```sh
cargo test --locked --manifest-path meridian/river/Cargo.toml --bin meridian-ui
python3 -B -m unittest discover -s meridian/river/m12/view
```

The [worker benchmark](bench.py) changes Tally's count. Run it only
in a disposable ARM64 builder with the apps and worker installed and the
same private test home and build marker as the image checks. It measures 1,000 actions per
app after 50 warmups, including Python request construction, pipe I/O,
Luau dispatch, projection and JSON validation. A second pass measures
120 groups of eight Add clicks after ten warmups. Use a fresh home with
the default step and count so the run stays below the counter limit. GTK and display timing
are outside this measurement.
