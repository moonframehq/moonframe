# Meridian guest session

Install `session.py` at `/opt/meridian/session.py` in the disposable Alpine
arm64 guest. After seatd and the DRM and input devices are available, init
runs `python3 -Bu /opt/meridian/session.py` with real and effective
UID 1000, `PATH`, `HOME`, `XDG_RUNTIME_DIR=/run/user/1000` and
`LIBSEAT_BACKEND=seatd`. The kernel command line must include `meridian.lab=1`.

River 0.5.2 uses DRM, libinput and pixman with Xwayland disabled. The
supervisor creates a private runtime under the supplied directory and checks
the Wayland socket's Linux peer PID and UID before handing the connected
stream to `/usr/bin/meridian-river` on stdin. Only foot gets a display name.
The default WM tiles **Workspace** (blue) and **Console** (green) in that
order. Both run the same fixed Python prompt. Typed text never runs as code.

## Serial and keyboard sequence

1. Wait for `M09 READY` on stdout. Both prompts have started and the WM has
   reported focus on the second client, both maps and the two-window render.
   This is a WM milestone. The host verifies actual scanout separately.
2. Type lowercase `meridian` and press Return. The focused terminal prints
   **Meridian received** and the supervisor emits `M09 INPUT` once.
3. Type lowercase `quit` and press Return. Both prompts exit, foot closes
   both windows and the WM must report `finished`. The supervisor terminates
   River, removes the private runtime and exits zero on success.

Diagnostics go to stderr. Startup allows 60 seconds, then automated mode
allows 120 seconds each for confirmation and quit. An early quit fails
automation. Add `meridian.interactive=1` to remove both keyboard deadlines
and allow immediate quit once ready. Shutdown allows 10 seconds before
cleanup. After socket discovery the supervisor waits on events without
sampling frames.

## Unit tests

From the repository root, run `python3 -B -m unittest discover -s meridian/river/m09/session`.
The tests simulate peer credentials, process pipes and prompt events. Real
seat access, keyboard delivery and visible colors require the QEMU run.
