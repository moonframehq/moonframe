"""Single-use sleep gate for a disposable nested session. No unlock operation."""
import os
import select


class LockFailure(RuntimeError):
    pass


def wait_ready(fd, locker, timeout):
    # swaylock --ready-fd writes one newline. A helper may inherit the writer,
    # so also watch the foreground process itself. Death wins a readiness race.
    child = os.pidfd_open(locker.pid)
    try:
        readable, _, _ = select.select([fd, child], [], [], timeout)
        if not readable:
            raise LockFailure("lock acknowledgement timed out")
        if child in readable or os.read(fd, 2) != b"\n" or locker.poll() is not None:
            raise LockFailure("locker exited or did not acknowledge")
    finally:
        os.close(child)


class Coordinator:
    """Run synchronously on the supervisor, never on the WM dispatch thread.

    launch(writer) starts a foreground locker inheriting just that ready pipe
    besides its standard descriptors. confirmed() checks compositor evidence.
    terminate() must stop and reap the private compositor before returning.
    """

    def __init__(self, launch, confirmed, terminate):
        self.launch = launch
        self.confirmed = confirmed
        self.terminate = terminate
        self.events = []
        self.locker = None
        self.ended = False

    def __enter__(self):
        if self.ended or self.events:
            raise LockFailure("session already used")
        return self

    def __exit__(self, *_):
        self.close()

    def close(self):
        if not self.ended:
            self.terminate()
            self.ended = True
            self.events.append("session-terminated")

    def _check(self):
        if self.locker.poll() is not None:
            raise LockFailure("locker exited")
        # The compositor witness may block awaiting an independent WM event.
        if not self.confirmed() or self.locker.poll() is not None:
            raise LockFailure("lost or missing session lock")

    def _step(self, previous, event, action):
        try:
            current = self.events[-1] if self.events else None
            if self.ended or current != previous:
                raise LockFailure(f"cannot enter {event} from {current}")
            action()
            self.events.append(event)
        except BaseException:
            self.close()
            raise

    def lock(self, timeout=8):
        def acquire():
            reader, writer = os.pipe()
            try:
                try:
                    self.locker = self.launch(writer)
                finally:
                    os.close(writer)
                wait_ready(reader, self.locker, timeout)
                self._check()
            finally:
                os.close(reader)

        self._step(None, "lock-acknowledged", acquire)

    def simulate_sleep(self):
        self._step("lock-acknowledged", "simulated-sleep", self._check)

    def simulate_resume(self):
        self._step("simulated-sleep", "simulated-resume-locked", self._check)

    def verify_locked(self):
        self._step("simulated-resume-locked", "still-locked", self._check)
