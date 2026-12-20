# Meridian on nested River

This is a Linux test window manager with a single screen on the first logical
output. The standalone Cargo workspace depends on `../../crates/meridian-layout`.
All Wayland dependencies are Linux-only and local to this workspace. Moonframe
does not start River or link this binary.

## Run the test

From the checkout root with Docker running and an unused destination path:

```sh
sh meridian/river/docker-smoke.sh /tmp/meridian-m03-results
```

The runner copies the root Cargo manifest, portable layout crate and River
client into a disposable container. It leaves the checkout unchanged.

The runner uses a pinned Alpine base image, installs the packages listed in
[docker-smoke.sh](docker-smoke.sh) inside the container and runs the build and
session as an unprivileged user. It needs registry, Alpine edge and crates.io
access during setup. Edge rolls forward, so keep the generated `packages.txt`
when comparing runs. If River 0.5.2-r0 ages out of edge, supply a mirror of
the matching packages or revalidate the version and protocol before updating
the recipe. The runner mounts no host paths, display sockets or devices.
It uses a fresh `meridian-m03-<pid>` container and removes it on exit.

On Linux with those tools already installed, and Rust 1.100 or newer,
run these commands from `meridian/river`.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
python3 smoke.py "${CARGO_TARGET_DIR:-target}/debug/meridian-river" /tmp/meridian-m03-session
```

Use a new evidence directory each time. The Python harness creates its own
0700 runtime and home, discards the ambient display and session environment,
starts headless Weston with the kiosk shell and pixman, then forces River's
Wayland backend and pixman with Xwayland disabled. Only River connects to the
parent. The harness opens the new River socket and passes the connected Unix
stream to the WM on stdin. The WM never discovers a display on its own.
Run the harness directly, without a desktop startup file or a River init script.

## Protocol and policy

The vendored MIT XML is the unmodified
[River v0.5.2 protocol](https://codeberg.org/river/river/src/tag/v0.5.2/protocol/river-window-management-v1.xml).
Verify it from this folder with:

```sh
curl -fsSL https://codeberg.org/river/river/raw/tag/v0.5.2/protocol/river-window-management-v1.xml | cmp - river-window-management-v1.xml
```

SHA-256 is `2e53b284c06b710e980eeed9d4ad77fbd1eb9ffdebb23ef5b8394933037d7739`.
The protocol name ends in v1. The manager interface version in this release
is **6**. The generated client negotiates 2 through 6 because clipping needs
version 2. The smoke test checks the release and live version 6 binding.
River Classic has no compatible manager global.

* On first manage, advertise empty capabilities for each window. The WM
  does not implement maximize, minimize, fullscreen or the window menu.
  The smoke test checks the capability arrays received by both clients.
* During manage, propose equal columns in creation order. Use M01 for
  translated geometry, clipping, stacking and focus. New windows and seat
  interactions request focus. After close, restore the top surviving window.
* During render, position and show windows only after River reports their
  actual dimensions. Clip relative to the window. A terminal can round to
  whole cells, so a proposed tile and its contents can differ in size.
* After the last close and empty render, send `stop`, dispatch until
  `finished`, then destroy the objects. Never request `exit_session`.
  The harness terminates its own child groups and removes the private runtime
  on success, timeout, exception or handled termination.

## Evidence

The Docker result has `packages.txt` and a `session/` directory. Start with
`wm.log` and `pair.png`. The Python test checks the following independently:

- A plain launch without a socket fails. A second connected WM receives
  `unavailable` while the first remains active (see `probe.log`).
- Grim captures the nested output before mapping, after one and two maps,
  after closing the second client and after the last unmap. Pillow checks
  the two column samples against the clients' distinct backgrounds and the
  original empty output.
- wtype sends real Wayland virtual keyboard events only to the private River
  socket. Each foot terminal runs a line reader. The two `.input` files must
  contain exactly the intended lines, including restored focus on terminal
  one. Client traces must show keyboard entry and xdg-toplevel destruction.
- The ordered manager trace must show proposals, focus, manage/render
  boundaries, both maps and closes, cleared focus and the stop handshake.

Observed on Linux arm64 with Weston 16.0.0, River 0.5.2, wlroots 0.20.2
and foot 1.28.0 (selected lines from the real run):

```text
bound river_window_manager_v1 version=6
output size=1280x720
map id=1 at=0,0 actual=1278x696 clip=1280x720
focus id=2
update id=1 at=0,0 actual=634x696 clip=640x720
map id=2 at=640,0 actual=634x696 clip=640x720
closed id=2 mapped=true
focus id=1
update id=1 at=0,0 actual=1278x696 clip=1280x720
closed id=1 mapped=true
focus cleared
manage_finish windows=0
render_finish windows=0
stop
finished
```

This exercises a single output and shared focus across seats. It does not
validate hardware presentation timing, hotplug, pointer gestures, independent
multi-seat focus, popups, fullscreen, drag and drop or the pull-down shell.

## Captured session

These are the inner 1280 × 720 output from the Linux arm64 smoke run.
Each client echoes what its keyboard received. The first terminal regains
focus and gets the whole output when the second exits.

![Two mapped clients](../../docs/screenshots/meridian-river/pair.png)
![Input returned to the first client](../../docs/screenshots/meridian-river/restored.png)
