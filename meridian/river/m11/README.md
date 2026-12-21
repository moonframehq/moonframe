# M11 · A Moonframe app on the Meridian desktop

Tasks is a small checklist that lives in the guest home. The same River
session tiles it beside Field Notes and Files. Each has its own process.

![The launcher, Tasks, Field Notes and Files on River](screenshots/all.png)

## Run it

Use the [M10 setup](../m10/README.md) with a new desktop image. Run
from the repository root with Docker, Python 3.10+ and ARM64 QEMU.
The default accelerator is HVF on Apple Silicon. Add `--accel tcg`
to either Python command for software emulation.

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh --desktop "$work/image"
python3 -B meridian/river/m11/verify.py "$work/image" "$work/proof"
python3 -B meridian/river/m10/desktop.py "$work/image" "$work/manual" \
    --interactive --home "$HOME/.meridian-m10"
```

Reuse your private home directory across interactive launches. Give each
run a new evidence directory. The automated proof always makes its own
disk. The disk is unencrypted. Keep personal data out of the lab.

- Press **T** in the launcher. Type a task and press **Return**.
- Click the checkbox or use **Ctrl+D** to toggle the first row.
  **Clear completed** removes every checked item.
- **Esc** closes the window. Submitted changes are saved automatically.
  Unsubmitted text is discarded. Close all apps and press **Q** to shut down.

## How it works

The [session](../m10/session/README.md) launches a fixed
[GTK 3 renderer](view/README.md). Its background thread starts the
Rust worker, which loads the [Luau app](../apps/tasks/main.luau) in
a Moonframe Workspace. The worker reads the rendered panel and routes
input to its current actions. Luau owns the checklist and its summary.
The renderer translates this specific panel into Wayland controls.
For a shared renderer that handles two other Luau apps, see [M12](../m12/README.md).

The [worker](../apps/tasks/README.md) accepts one command per revision,
stores up to 24 single-line tasks and replies after syncing the file and
directory. No user data goes to the guest's serial log. The private
file lives in the same persistent guest home as Notes. These trusted
clients run as the same user and share filesystem access.

## What the proof checks

The first boot runs the Notes workflow, launches Tasks, adds three tasks
through the virtual keyboard and completes the first one. The second
boot reads the note in both apps, checks that Tasks restored the same
labels and completion state and toggles the first row back. Both boots
require clean shutdown. Compare the right tile in `first/done.png` and
`second/tasks.png`. The proof assumes the fixed 1280 × 720 guest layout.

![Restored Tasks window](screenshots/tasks.png)

```sh
cargo test --locked --manifest-path meridian/river/Cargo.toml --bin meridian-tasks
python3 -B -m unittest discover -s meridian/river/m11
python3 -B -m unittest discover -s meridian/river/m11/view
```
