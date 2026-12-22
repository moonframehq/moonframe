# Meridian M10 · A desktop that remembers a note

Boot a small ARM64 workstation. Open Field Notes, write a note, save,
power off and read it again in Files. The launcher, Field Notes and Files
run in separate Wayland clients under the existing Meridian WM on River.

![Meridian with Field Notes and Files open](screenshots/both.png)

## Build and try

Run these commands from the repository root with Docker running and
ARM64 Linux containers available. The [M09 builder](../m09/README.md)
downloads Alpine edge packages and Cargo dependencies. The host needs
Unix, Python 3.10+ and QEMU with qemu-system-aarch64 and descriptor sets.
The default uses HVF on Apple Silicon. Add `--accel tcg` for software
emulation. Build and run only trusted images.

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh --desktop "$work/image"
python3 -B meridian/river/m10/desktop.py "$work/image" "$work/check"
```

For an interactive session use a new evidence directory each time.
Choose an unused home directory name on first launch. Keep that same
name on subsequent launches. The disk is plain text at rest.

```sh
python3 -B meridian/river/m10/desktop.py "$work/image" "$work/run1" \
    --interactive --home "$HOME/.meridian-m10"
```

- With the launcher focused, **N** opens Field Notes and **F** opens
  Files. **T** opens [Tasks](../m11/README.md) on current images.
  **C** and **A** open [Convert and Tally](../m13/README.md).
  **S** opens [Split](../m14/README.md) to divide a bill.
  Up to three app windows fit alongside the launcher on each of the
  [two desks](../m15/README.md). Use **Alt+1** or **Alt+2** to switch,
  **Alt+Space** to focus the launcher and **Ctrl+K** to search.
- **Ctrl+S** saves the single Field notes.txt document. **Ctrl+R** in Files
  refreshes the read-only Documents listing and preview.
- Click a tile to focus it. **Esc** closes an app. Confirm changes in
  Notes. With all apps closed, **Q** shuts down. Wait for QEMU to exit
  before relaunching. Closing QEMU directly risks data loss.

## What persists

Only the guest home persists. The builder formats a blank 64 MiB ext4
image inside its container. The launcher makes a private copy and passes
the locked, validated file descriptor to QEMU. It refuses a missing disk
in an existing home directory. The guest checks the label, mounts with
nodev, nosuid and noexec, runs as uid 1000, then syncs and unmounts on
shutdown. No host share or network adapter is attached. Keep the private
directory on a local filesystem with advisory locks. Back it up only
while stopped.

This experiment uses the single-screen WM and a catalog with six bundled apps.
It does not yet include a Moonframe shell, package installation, multiple
users, general file management or a production recovery system.
See the [launcher](shell/README.md), [session](session/README.md) and
[storage](apps/README.md) contracts for scope and failure handling.

## Verification

The default driver creates a separate disposable disk in the evidence
directory. On the first boot it sends real keyboard input and saves
`morning tide`. A second QEMU process opens Files and Field Notes from
the same disk. Both runs require ordered markers, visible text in the
guest framebuffer, an exact file check as the guest user, and shutdown
after unmount. The evidence directory contains first/ and second/ with
PNG captures and QEMU and serial logs. The driver limits each automated
boot to 120 seconds on HVF or 360 seconds on TCG. Interactive sessions
omit the fixture check and do not type or take screenshots.

```sh
for part in . apps session shell; do
    python3 -B -m unittest discover -s "meridian/river/m10/$part" || exit 1
done
```

The packet-boundary test needs Unix SOCK_SEQPACKET support on Linux.
