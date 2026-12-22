# M14 · A catalog for the Meridian desktop

The [catalog](apps.json) sets the order, keyboard shortcuts and artwork for
six bundled apps. The supervisor and the launcher load it at startup.
The image builder and Rust worker use the same catalog to select the Luau
panels that ship in the image. The launcher still supports three open apps
at a time per [desk](../m15/README.md). Longer lists scroll independently of the power button.

![Six apps in the guest launcher](screenshots/launcher.png)

## Try Split

With the launcher focused, press **S**, enter **12.01** and press **+**
on the panel. Two people pay $4.00 and one pays $4.01. Split handles USD
in whole cents, from $0 to $999,999.99, for 1 through 99 people.
Escape closes the window and drops the bill.

![An uneven bill for three](screenshots/split.png)

## Register a panel

1. Add a trusted `apps/<id>/main.luau` next to [Split](../apps/split/main.luau).
   Use a titled panel and the [supported controls](../src/bin/ui/README.md).
   Match the panel title to its catalog title.
2. Append a row to [apps.json](apps.json). Choose an unused shortcut and reuse
   a bundled icon. The example below assumes an app under `apps/scale/`.
3. Rebuild the image. The builder validates the catalog, packages the listed
   panels and opens each one as the guest user with a disposable home.

```json
{"id":"scale","title":"Scale","detail":"Scale ingredients","key":"R","icon":"convert","kind":"panel"}
```

The [schema](../m10/session/README.md) reserves native apps and saved
checkpoints for specific built-in IDs. Only the bundled image supplies
code. The catalog accepts no command lines or paths. The guest shares
one account across trusted apps. Installing third-party code, searching
home directories and hot reloading the catalog are outside this prototype.

## Tally

The first Add or Subtract goes to the worker immediately. Consecutive
identical clicks queued while the worker is busy can share one durable
save. A different control ends the group. The worker validates each step
and keeps Undo per step. Only the final saved state is acknowledged.
Unacknowledged changes can be lost if the process stops. There is no timer.

## Verify

Follow the [M10 prerequisites](../m10/README.md#build-and-try) and run
from the repository root.

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh --desktop "$work/image"
python3 -B meridian/river/m12/demo.py "$work/image" "$work/proof"
python3 -B -m unittest discover -s meridian/river/m14
cargo test --locked --manifest-path meridian/river/Cargo.toml
```

For software emulation add `--accel tcg` to the demo. Both boots open all
four panels. On the second boot the proof changes the party size by pointer
and checks that the result changes. Inspect `second/three.png` for Split
and `second/all.png` for the three-app limit. The
[worker benchmark](../m12/bench.py) measures single requests and groups of
eight clicks against a disposable test home. The numbers exclude GTK and
display time.
