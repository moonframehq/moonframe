"""Sleep in the kernel until a transcript changes or Simple closes stdin."""

import ctypes
import select
import sys


class Inotify:
    def __init__(self):
        self.lib = ctypes.CDLL(None, use_errno=True)
        self.fd = self.lib.inotify_init1(os.O_CLOEXEC)
        if self.fd < 0:
            raise OSError(ctypes.get_errno(), "inotify_init1")
        self.paths = {}

    def watch(self, path, directory):
        if not directory:
            return
        # MODIFY, ATTRIB, CLOSE_WRITE, MOVE, CREATE, DELETE, DELETE_SELF,
        # MOVE_SELF, ONLYDIR and DONT_FOLLOW. Do not wake on reads.
        wd = self.lib.inotify_add_watch(self.fd, os.fsencode(path), 0x03000FCE)
        if wd < 0:
            raise OSError(ctypes.get_errno(), "inotify_add_watch")
        self.paths[wd] = path

    def wait(self):
        import struct
        while True:
            ready, _, _ = select.select([0, self.fd], [], [])
            if 0 in ready:
                sys.exit(0)
            data = os.read(self.fd, 65536)
            at = 0
            while at < len(data):
                wd, mask, _, size = struct.unpack_from("iIII", data, at)
                at += 16
                name = os.fsdecode(data[at:at + size].split(b"\0")[0])
                at += size
                if not name or wd not in self.paths:
                    return
                path = os.path.join(self.paths[wd], name)
                for app, (root, _) in ROOTS.items():
                    if root == path or root.startswith(path + os.sep):
                        return
                    if path.startswith(root + os.sep) and (
                        mask & 0x40000000 or wanted(app, name) or name == ".project_root"
                    ):
                        return

    def close(self):
        os.close(self.fd)


class Kqueue:
    def __init__(self):
        import resource
        soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
        if soft < 65536:
            resource.setrlimit(resource.RLIMIT_NOFILE, (min(65536, hard) if hard > 0 else 65536, hard))
        self.queue = select.kqueue()
        self.files = {}
        self.queue.control([select.kevent(0, filter=select.KQ_FILTER_READ)], 0)

    def watch(self, path, directory):
        if path in self.files:
            return
        flags = getattr(os, "O_EVTONLY", os.O_RDONLY) | os.O_NOFOLLOW | os.O_NONBLOCK
        fd = os.open(path, flags)
        self.files[path] = fd
        notes = select.KQ_NOTE_WRITE | select.KQ_NOTE_DELETE | select.KQ_NOTE_RENAME | select.KQ_NOTE_ATTRIB
        self.queue.control([select.kevent(fd, filter=select.KQ_FILTER_VNODE, fflags=notes)], 0)

    def wait(self):
        if self.queue.control(None, 1)[0].ident == 0:
            sys.exit(0)

    def close(self):
        self.queue.close()
        for fd in self.files.values():
            os.close(fd)


def wait_for_change(previous):
    while True:
        backend = Inotify() if sys.platform.startswith("linux") else Kqueue()
        try:
            def arm(path, directory):
                while True:
                    try:
                        backend.watch(path, directory)
                        return
                    except (FileNotFoundError, NotADirectoryError):
                        if not directory:
                            return
                        parent = os.path.dirname(path)
                        if not parent or parent == path:
                            raise
                        path = parent

            current, _, _ = snapshot(arm)
            if current != previous:
                # A bounded coalescing window, even under continuous writes.
                if not select.select([0], [], [], 0.5)[0]:
                    sys.exit(42)
                return
            backend.wait()
        finally:
            backend.close()


wait_for_change(sys.argv[1])
