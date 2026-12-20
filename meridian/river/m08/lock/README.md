# M08 · Nested lock and simulated resume

From the repository root with Docker running, supply a new evidence directory.

```sh
sh meridian/river/m08/lock/run.sh /tmp/meridian-m08-lock-01
```

The runner uses the [River smoke](../../docker-smoke.sh) Alpine image and
River 0.5.2-r0. Setup needs Alpine edge and crates.io access. It runs the
Python tests, builds Meridian with two jobs and disconnects the container
network before starting the scenarios. Each uses its own headless Weston,
nested River, Meridian WM, foot, private home and runtime as an unprivileged
user. Both D-Bus addresses point to a nonexistent private socket. There are
no host mounts, display sockets, hardware devices or login services involved.

## What must pass

* **normal** sends Escape with wtype to a raw foot reader. The foreground
  swaylock must write its ready newline, receive `ext_session_lock_v1.locked`
  and cause Meridian to receive `river_window_manager_v1.session_locked`.
  The driver probes input while locked and again after simulated sleep and
  resume. Each Escape must reach swaylock. Foot must get no further keyboard
  events or bytes. The supervisor kills and reaps only the nested River
  before cleaning up clients. There is no unlock request.
* **unavailable** starts swaylock with a missing private display socket.
  The gate must terminate the session without acknowledging or sleeping.
* **crash** kills the locker during simulated sleep. Resume must fail and
  end the session. Neither failure case retries or returns to the desktop.

Inspect `packages.txt`, each case's `events.txt`, protocol logs and
`terminal.input` (one byte, hex 1b). Compare `normal/before.png`,
`locked.png` and `resumed.png` with `probes.txt`. Failure cases record
`refusal.txt`. Missing dependencies, unsupported protocols or trace formats,
timeouts, unexpected input and failed captures fail the run. The runner
copies available evidence on exit and removes its own container.

[Coordinator](coordinator.py) is a single-use synchronous gate for the
supervisor. [Unit tests](test_lock.py) use real pipes and Linux pidfds for
readiness, failure and ordering. The live checks rely on trusted fixtures
and Wayland debug logs in a fresh lab. Never collect those logs from a real
user session. The gate checks at transitions, with no background monitor.
Sleep and resume are controlled in-process events only. This does not test
hardware suspend, logind inhibitors, authentication or unlocking. No
password is entered or submitted. No WM, rendering or input hot path changes
are involved, so before/after frame metrics do not apply.
