"""Private nested Meridian portal exercise. Only invoked by run.sh."""
import os
import signal
import socket
import subprocess
import tempfile
import time
import traceback
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

from gi.repository import Gio, GLib
from PIL import Image

from client import BUS, BUS_PATH, DESKTOP, Portal, call, current_owner

LOGS = Path("/lab/evidence")
WM = "/lab/meridian/river/target/debug/meridian-river"
GTK = "org.freedesktop.impl.portal.desktop.gtk"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def executable(service):
    # Distributions install libexec helpers in different directories.
    entry = Path("/usr/share/dbus-1/services") / f"{service}.service"
    command, = [line[5:] for line in entry.read_text().splitlines() if line.startswith("Exec=")]
    path = Path(command.split()[0])
    require(path.is_absolute() and path.is_file(), f"bad executable for {service}")
    return str(path)


class Lab:
    def __init__(self, home):
        self.home = home
        self.runtime = home / ".run"
        self.runtime.mkdir(mode=0o700)
        self.children = {}
        self.env = dict(PATH="/usr/bin:/bin", LANG="C.UTF-8", HOME=str(home),
                        XDG_CONFIG_HOME=str(home / ".config"), XDG_RUNTIME_DIR=str(self.runtime),
                        XDG_CURRENT_DESKTOP="Meridian", XDG_SESSION_TYPE="wayland",
                        GDK_BACKEND="wayland", GIO_USE_VFS="local", NO_AT_BRIDGE="1",
                        GSETTINGS_BACKEND="dconf", GTK_USE_PORTAL="0")
        config = home / ".config/xdg-desktop-portal"
        config.mkdir(parents=True)
        (config / "portals.conf").write_text(
            "[preferred]\ndefault=none\norg.freedesktop.impl.portal.Settings=gtk\n"
            "org.freedesktop.impl.portal.FileChooser=gtk\n")
        (home / "Artwork.txt").write_text("Tidal Light\n")

    def start(self, name, command, stdin=subprocess.DEVNULL, **extra):
        with (LOGS / f"{name}.log").open("wb") as log:
            self.children[name] = subprocess.Popen(
                command, cwd=self.home, env={**self.env, **extra}, stdin=stdin,
                stdout=log, stderr=subprocess.STDOUT, start_new_session=True)

    def stop(self, name, sig=signal.SIGTERM):
        child = self.children[name]
        if child.poll() is None:
            os.killpg(child.pid, sig)
            try:
                child.wait(timeout=2)
            except subprocess.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait(timeout=2)
        del self.children[name]

    def wait(self, label, predicate, timeout=15):
        context = GLib.MainContext.default()
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            for _ in range(64):
                if not context.iteration(False):
                    break
            for name, child in self.children.items():
                require(child.poll() is None, f"{name} exited during {label}, see {name}.log")
            if value := predicate():
                return value
            time.sleep(0.04)
        raise TimeoutError(label)

    def trace(self):
        return (LOGS / "wm.log").read_text(errors="replace")

    def display(self):
        self.start("weston", ["weston", "--no-config", "--backend=headless", "--renderer=pixman",
                              "--shell=kiosk-shell.so", "--width=1920", "--height=1080",
                              "--idle-time=0", "--socket=parent"])
        self.wait("parent", (self.runtime / "parent").is_socket)
        self.start("river", ["river", "-no-xwayland", "-log-level", "info"],
                   WAYLAND_DISPLAY="parent", WLR_BACKENDS="wayland", WLR_RENDERER="pixman")
        display, = self.wait("nested socket", lambda: [
            p for p in self.runtime.glob("wayland-*") if p.is_socket()])
        self.env["WAYLAND_DISPLAY"] = display.name
        with socket.socket(socket.AF_UNIX) as sock:
            sock.connect(str(display))
            self.start("wm", [WM], stdin=sock)
        self.wait("WM", lambda: "render_finish windows=0" in self.trace())
        # Meridian stops after its last client closes. Keep one synthetic tile.
        self.start("anchor", ["foot", "-S", "-a", "meridian-lab", "sh", "-c",
                              "echo Meridian portal lab; exec sleep 180"])
        self.wait("anchor", lambda: "map id=1 " in self.trace())
        # Attach both devices before GTK binds the seat. Keep them through restart.
        self.start("keyboard", ["wtype", "-k", "Shift_L", "-s", "180000"])
        self.start("pointer", ["/lab/meridian/river/target/pointer"], stdin=subprocess.PIPE)
        self.point(320, 360)

    def point(self, x=0, y=0, button=0, down=0):
        pipe = self.children["pointer"].stdin
        pipe.write(f"{x} {y} {button} {down}\n".encode())
        pipe.flush()
        time.sleep(0.06)

    def connect(self):
        path = self.runtime / "bus"
        address = f"unix:path={path}"
        self.env["DBUS_SESSION_BUS_ADDRESS"] = address
        self.start("bus", ["dbus-daemon", "--session", "--nofork", f"--address={address}"])
        self.wait("session bus", path.is_socket)
        flags = Gio.DBusConnectionFlags
        self.bus = Gio.DBusConnection.new_for_address_sync(
            address, flags.AUTHENTICATION_CLIENT | flags.MESSAGE_BUS_CONNECTION, None, None)
        self.bus.set_exit_on_close(False)

    def service(self, name, service):
        extra = {"WAYLAND_DEBUG": "client"} if service == GTK else {}
        self.start(name, [executable(service)], G_MESSAGES_DEBUG="all", **extra)
        owner = self.wait(service, lambda: current_owner(self.bus, service), timeout=35)
        pid, = call(self.bus, BUS, BUS_PATH, BUS, "GetConnectionUnixProcessID",
                    GLib.Variant("(s)", (owner,)), "(u)")
        require(pid == self.children[name].pid, f"unexpected owner for {service}")
        print(name, owner, "pid", pid)
        return owner

    def settings(self, portal):
        old = portal.read()
        require(old in (0, 1, 2), f"unexpected color scheme {old}")
        target = 0 if old == 1 else 1
        value = "default" if target == 0 else "prefer-dark"
        print("Settings.ReadOne color-scheme", old)
        # Only this separate fixture writes the disposable user's dconf.
        writer = """
import sys
from gi.repository import Gio
settings = Gio.Settings.new("org.gnome.desktop.interface")
if not settings.set_string("color-scheme", sys.argv[1]):
    raise RuntimeError("color-scheme is not writable")
Gio.Settings.sync()
"""
        subprocess.run(["python3", "-I", "-c", writer, value], env=self.env,
                       cwd=self.home, check=True, timeout=6)
        self.wait("SettingChanged", lambda: portal.scope.scheme == target)
        require(portal.read() == target, "settings signal and read disagree")
        print("SettingChanged and ReadOne", target)
        return target

    def chooser(self, portal, label):
        before = self.trace().count("map id=")
        ticket = portal.open()
        print(label, "OpenFile", ticket)
        self.wait("chooser map", lambda: self.trace().count("map id=") > before)
        path = LOGS / f"{label}.png"

        def painted():
            subprocess.run(["grim", str(path)], env=self.env, check=True, timeout=4)
            with Image.open(path) as image:
                w, h = image.size
                require((w, h) == (1920, 1080), f"unexpected output {image.size}")
                # Reject the empty output and solid fills on the new tile.
                crop = image.crop((w // 2, 0, w, h)).convert("L")
                return sum(n > 100 for n in crop.histogram()) > 8

        self.wait("chooser pixels", painted)
        require(portal.scope.pending == ticket, "chooser completed before input")
        return ticket

    def dismissed(self):
        def unmapped():
            after_map = self.trace().rsplit("map id=", 1)[-1]
            return "closed id=" in after_map and "render_finish windows=1" in after_map

        self.wait("chooser unmap", unmapped)

    def click_cancel(self, portal):
        ticket = portal.scope.pending
        # GTK 3's header places Cancel at (1008, 23) in this 1920x1080
        # two-tile layout. The shared driver uses a 1280x720 absolute range.
        self.point(672, 15)
        self.point(button=272, down=1)
        self.point(button=272)
        self.point(320, 360)
        self.wait("Request.Response", lambda: portal.scope.result is not None)
        portal.ensure_owner()
        require(portal.scope.result == (1, False), "expected cancellation without URIs")
        print("Cancel -> Response 1 without URIs", ticket)
        self.dismissed()
        return ticket, portal.scope.result

    def exercise(self):
        self.display()
        self.connect()
        self.service("gtk", GTK)
        owner = self.service("portal", DESKTOP)
        first = Portal(self.bus, owner)
        try:
            expected = self.settings(first)
            self.chooser(first, "cancel")
            delayed = self.click_cancel(first)
            close = self.chooser(first, "close")
            require(first.cancel(close) and not first.cancel(close), "Close was not single-use")
            self.dismissed()
            print("Request.Close dismissed chooser")
            abandoned = self.chooser(first, "loss")
            self.stop("portal", signal.SIGKILL)
            self.wait("NameOwnerChanged", lambda: first.scope.owner is None)
            require(first.scope.pending is None and first.scope.scheme is None
                    and first.scope.result is None and not first.cancel(abandoned),
                    "owner loss retained state")
            require(current_owner(self.bus) is None, "unexpected reactivation")
            print("frontend lost, cleared request and setting")
        finally:
            first.disconnect()

        # A backend can retain an orphan dialog. Only tear down our own child.
        self.stop("gtk")
        self.dismissed()
        self.service("gtk-restarted", GTK)
        replacement = self.service("portal-restarted", DESKTOP)
        require(owner != replacement, "owner did not change")
        second = Portal(self.bus, replacement)
        try:
            require(second.read() == expected, "setting lost on restart")
            fresh = self.chooser(second, "recovered")
            require(fresh.path != abandoned.path and not second.scope.finish(*delayed)
                    and second.scope.pending == fresh, "accepted stale response")
            print("rejected replay of earlier Response")
            self.click_cancel(second)
        finally:
            second.disconnect()


def main():
    require(os.getuid() != 0 and Path.cwd() == Path("/lab/portals")
            and LOGS.is_dir() and Path(WM).is_file(), "run inside the disposable lab")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="meridian-portal-") as directory:
        lab = Lab(Path(directory))
        try:
            lab.exercise()
        finally:
            for name in reversed(list(lab.children)):
                lab.stop(name)
    print("PASS Meridian portals")


if __name__ == "__main__":
    with (LOGS / "session.log").open("x", buffering=1) as log:
        with redirect_stdout(log), redirect_stderr(log):
            try:
                main()
            except Exception:
                traceback.print_exc()
                raise
