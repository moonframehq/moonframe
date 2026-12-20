# M08 · Recover the nested Meridian WM

From the checkout root, give Docker a destination that does **not** exist.

```sh
sh meridian/river/m08/recovery/run.sh /tmp/meridian-recovery-01
```

The disposable lab uses the parent smoke test's pinned Alpine image, River
0.5.2, two build jobs and no mounts. Setup needs Alpine edge and crates.io.
If the pinned package disappears, use a matching package mirror or revalidate
the protocol before updating. The runner disconnects the lab network before
running the tests as an unprivileged user. It copies out evidence even on
failure and removes only its own container. Start with `tests.log` and
`session.log` in the destination.

## Observed on River 0.5.2

All three scenarios passed with Weston 16.0.0, wlroots 0.20.2, pixman and
foot 1.28.0. **Both terminals survived the WM crash. Focus changed.**
Blue had focus immediately before SIGKILL. On the same River process the
new WM enumerated both windows, tiled blue left and green right again
and initially focused green. Click the intended window before typing.
The test clicked blue and typed `again`, clicked green and typed `after`,
then closed green and typed `alone` in blue without another click.

Two runs took **144.0 ms** and **138.0 ms** from requesting SIGKILL to
observing the replacement's two-window `render_finish`. This includes the 100 ms retry
delay and sampling overhead (the driver checks every 40 ms).
It measures recovery at the WM protocol boundary. No rendering or input
hot path changed, and this run did not measure display presentation.

Three consecutive WM kills exhausted both retries. In the separate River
loss case, foot reported a broken Wayland pipe and its shell received
SIGHUP. The supervisor started no replacement. Save work independently
of the compositor if it must survive a session loss.

## What to inspect

* **recover/** runs headless Weston → River → Meridian. Both terminals
  advertise `studio`. The driver identifies tiles by pixels and targets
  only the WM child's pidfd. Compare `wm-1.log` and `wm-2.log` for the
  fresh v6 binding and reused window numbers. A delayed termination request
  for the old WM must fail. Each foot trace must show one xdg toplevel.
  `before.png` precedes the last pre-crash click. Compare `recovered.png`,
  `input.png`, `survivor.png` and both `.input` files for retained text
  and subsequent input. The last close must finish the WM without restart.
* **exhaust/** kills each successfully bound WM until the lifetime budget
  runs out. River must still be alive. Each `supervisor.log` records launch
  and retirement times, process IDs, statuses and the terminal outcome.
* **lose_compositor/** kills the private River process in a separate session
  with a live terminal. This ends supervision. Client processes may disappear
  or outlive their connection. No WM connects to a successor compositor.

The runner also executes `python3 -B -m unittest -v test_supervisor` in this
directory. These Linux tests use child processes and a private Unix listener
to check fresh connections, stale handles, clean exit, bounded backoff,
interrupted shutdown and a substituted socket. For the live test on a prepared
Linux lab, build the WM and pointer per the [parent README](../../README.md),
then run `python3 -B m08/recovery/scenario.py "$binary" EMPTY_DIR`
from `meridian/river` with an empty evidence directory.

## Policy and limits

The opt-in supervisor watches pidfds and a shutdown socket on a worker
thread. It retries abnormal exits of the plain single-screen WM at most
twice per session, after 100 ms and 400 ms. Each attempt opens a new socket
to the original live River process and checks its peer PID and UID before
passing the connection on stdin. A missing socket or wrong peer stops
recovery. Shutdown interrupts backoff and reaps the WM, escalating from
TERM to KILL after one second. The caller owns the compositor and clients.

Placement and focus follow fresh WM policy. No app ID, title, saved window
number, grant, playback command or provider is restored. A failed rebind,
missing enumeration or input timeout fails the lab and preserves logs.
There is no automatic session relaunch or client reconstruction. This tests
crashes in a trusted private lab, without hang detection, login integration
or isolation from hostile code running as the same user.
