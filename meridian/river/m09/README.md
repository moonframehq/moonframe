# Boot Meridian on ARM64 Linux

This disposable VM runs River on a virtual DRM device. Meridian manages
two real Wayland clients. Type `meridian` in the focused terminal and
press Return to see the guest confirm input. Type `quit` to close the
clients and power off. Both prompts accept only these two commands.

![The Meridian workspace and console after keyboard input](screenshots/input.png)

## Build and run

Run from the repository root. The build needs Docker with ARM64 Linux
support, Alpine edge and crates.io access. The host needs Python 3 and
`qemu-system-aarch64`. Use new directories under a writable parent.
The default accelerator is HVF on Apple Silicon. For software emulation
add `--accel tcg` to either Python command.

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh "$work/image"
python3 meridian/river/m09/driver/boot.py "$work/image" "$work/check"
```

For a visible window, reuse the same image with another output directory.

```sh
python3 meridian/river/m09/driver/boot.py "$work/image" "$work/manual" --interactive
```

The automated run checks the two screen regions, sends real virtual
keyboard events and compares the next frame. Inspect `ready.png`,
`input.png`, `serial.log` and `qemu.log` in the check directory.
The host expects the guest to acknowledge startup, input and shutdown.
See the [driver](driver/README.md) for deadlines and negative tests.

## What boots

1. [build.sh](build.sh) copies the locked River client and its workspace
   dependencies into a temporary container and builds the WM as a regular
   user. No host paths, sockets or devices are mounted.
2. [The image builder](image/build.sh) installs a separate Alpine root,
   extracts the ARM64 Image from linux-virt and includes the guest kernel's
   device modules in a compressed initramfs. It records package versions
   and module dependencies in `packages.txt` and `modules.txt`. Keep these
   with the captures. The base image is pinned, but edge packages move.
3. [Guest init](boot/README.md) starts eudev and seatd, waits for the
   graphics card and keyboard, and drops privileges before starting the
   [session](session/README.md). The supervisor gives Meridian a connected
   River socket and waits for the WM to finish before ending the session.

This is an opt-in test session with a virtual keyboard, tablet and GPU.
There is no parent compositor, disk, network interface, login manager,
persistent home or physical hardware test. XWayland is disabled. The M08
feature labs and the M07 record sleeve are separate from this boot path.

## Fast checks without a guest

```sh
python3 -B -m unittest discover -s meridian/river/m09/driver
python3 -B -m unittest discover -s meridian/river/m09/session
```
