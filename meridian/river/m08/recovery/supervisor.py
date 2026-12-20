"""Opt-in supervision for the plain, single-screen Meridian WM on Linux."""
import os
import select
import signal
import socket
import struct
import subprocess
import threading
import time
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True, eq=False)
class Generation:
    number: int
    pid: int
    log: Path


class Supervisor:
    """One owner, one already running nested River, at most two WM restarts.

    The caller owns River and its clients for the entire context. Only this
    thread reaps the WM. No window, grant or client metadata crosses launches.
    """

    delays = (0.1, 0.4)

    def __init__(self, binary, river, display, logs, *, debug=False):
        self.binary = binary
        self.river = river
        self.display = display
        self.logs = logs
        self.debug = debug
        self.result = None
        self._failure = None
        self._lock = threading.Lock()
        self._current = None
        self._thread = threading.Thread(target=self._run, name="meridian-wm")

    def __enter__(self):
        self._stop, self._wake = socket.socketpair()
        self._thread.start()
        return self

    def __exit__(self, *_):
        self._wake.close()  # EOF interrupts both pidfd waits and retry delays.
        self._thread.join()
        self._stop.close()
        if self._failure:
            raise self._failure

    @property
    def current(self):
        with self._lock:
            return self._current[0] if self._current else None

    def terminate(self, generation):
        """Request one WM restart. Never resolve a stale request by PID."""
        with self._lock:
            if not self._current or self._current[0] is not generation:
                return False
            try:
                signal.pidfd_send_signal(self._current[1], signal.SIGKILL)
            except ProcessLookupError:
                return False
            self._current = None
            return True

    def _run(self):
        try:
            if self.river.poll() is not None:
                self.result = "compositor-lost"
                return
            river_fd = os.pidfd_open(self.river.pid)
            try:
                with (self.logs / "supervisor.log").open("x", buffering=1) as trace:
                    self.result = self._monitor(river_fd, trace)
                    print(f"result={self.result}", file=trace)
            finally:
                os.close(river_fd)
        except Exception as error:
            self._failure = error
            self.result = "failed"

    def _monitor(self, river_fd, trace):
        def interrupted(timeout, child_fd=None):
            watch = [self._stop, river_fd]
            if child_fd is not None:
                watch.append(child_fd)
            ready, _, _ = select.select(watch, [], [], timeout)
            if river_fd in ready:
                return "compositor-lost"
            if self._stop in ready:
                return "shutdown"
            return None

        for number, delay in enumerate((0, *self.delays), 1):
            if reason := interrupted(delay):
                return reason
            log = self.logs / f"wm-{number}.log"
            with socket.socket(socket.AF_UNIX) as stream:
                stream.settimeout(1)
                try:
                    stream.connect(str(self.display))
                except OSError:
                    return interrupted(0) or "socket-lost"
                peer, uid, _ = struct.unpack("3i", stream.getsockopt(
                    socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i")))
                if peer != self.river.pid or uid != os.getuid():
                    return "wrong-peer"
                if reason := interrupted(0):
                    return reason
                # The child inherits blocking mode and only this connection.
                stream.setblocking(True)
                root = str(self.display.parent)
                env = dict(HOME=root, XDG_RUNTIME_DIR=root)
                if self.debug:
                    env["WAYLAND_DEBUG"] = "client"
                with log.open("xb") as output:
                    child = subprocess.Popen(
                        [self.binary], cwd=root, env=env, stdin=stream,
                        stdout=output, stderr=subprocess.STDOUT, start_new_session=True)
            try:
                generation = Generation(number, child.pid, log)
                print(f"{time.monotonic():.6f} launch={number} pid={child.pid} "
                      f"river={peer} delay={delay}", file=trace)
                fd = os.pidfd_open(child.pid)
                try:
                    with self._lock:
                        self._current = generation, fd
                    reason = interrupted(None, fd)
                finally:
                    with self._lock:
                        self._current = None
                    os.close(fd)
            finally:
                if child.poll() is None:
                    child.terminate()
                    try:
                        child.wait(timeout=1)
                    except subprocess.TimeoutExpired:
                        child.kill()
                        child.wait()
            print(f"{time.monotonic():.6f} retired={number} status={child.returncode}",
                  file=trace)
            reason = reason or interrupted(0)
            if reason:
                return reason
            if child.returncode == 0:
                return "finished"
        return "exhausted"
