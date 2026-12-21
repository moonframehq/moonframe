# M13 · Three apps, one renderer

Tasks, Convert and Tally each run in their own GTK 3 Wayland window and
Moonframe Workspace. The same renderer and worker binaries run all three.
The guest still uses the M10 launcher, River, Field Notes and Files.

![Convert, Tally and Tasks at 320 pixels per tile](screenshots/all.png)

## Try it

Use the [M10 prerequisites](../m10/README.md#build-and-try). From the repo root
build a new image, then run the extended two-boot proof or an interactive session.

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh --desktop "$work/image"
python3 -B meridian/river/m12/demo.py "$work/image" "$work/proof"
python3 -B meridian/river/m10/desktop.py "$work/image" "$work/session" \
    --interactive --home "$work/home"
```

Use a new evidence directory each run. Keep the same private home for
interactive boots. To try an upgrade, use a copy of a stopped M11 or M12
guest home. The disk is unencrypted. On hosts without HVF add `--accel tcg`.

1. Press **T**, enter a task and press **Return**. Click a checkbox or
   press **Ctrl+D** to toggle the first one. **Clear completed** removes
   checked rows. Labels may repeat. Each row has its own live control ID.
2. Focus the launcher and press **A**. Select a step and click **Add**.
   Open **C** for a conversion. Up to three apps fit beside the launcher.
3. Close each window with **Esc**, then press **Q** from the launcher.
   Boot with the same home. Tasks restores the checklist. Tally restores
   the count and step. Draft text, undo history and conversions stay local
   to their windows.

![Checked task after a restart](screenshots/tasks.png)

## What crosses the process boundary

The [Luau checklist](../apps/tasks/main.luau) uses ordinary buttons with a
`check` class and a controlled input with `submit`. The [Rust worker](../src/bin/ui/README.md)
projects checkboxes, validates the current revision and dispatches only
enabled routes. [GTK](../m12/view/README.md) queues edits before submission,
reuses native controls by ID, and waits for pending replies on close.

The worker validates a complete scene before saving. It only reports a
save after syncing the replacement file and directory. Tasks retains
M11's JSON format and home lock. Tally uses a separate directory lock,
so both can save at once. See the [checkpoint rules](../src/bin/ui/storage/README.md)
for permissions, size limits, failure handling and advisory lock limitations.
A storage error at startup leaves the window read-only. After a failed
commit, reopen the app to reload the file. Only trusted bundled apps are
supported. They share one guest account.

## Verification

The image builder tests all three installed apps under the desktop user
with a throwaway home. The QEMU proof still exercises Notes and Files.
It compares checklist labels and check states across boots, verifies the
saved count and fresh conversion, toggles a checkbox with the virtual
pointer and keyboard, and checks the three-app limit and shutdown veto.
Inspect `second/tasks.png`, `second/tally-initial.png` and `second/all.png`.

```sh
cargo test --locked --manifest-path meridian/river/Cargo.toml
python3 -B -m unittest discover -s meridian/river/m12/view
python3 -B -m unittest discover -s meridian/river/m10/session
python3 -B -m unittest discover -s meridian/river/m11
```
