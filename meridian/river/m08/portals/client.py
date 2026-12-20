"""Single-flight Meridian portal client. Run on a dedicated session worker."""
from dataclasses import dataclass
from secrets import token_hex

from gi.repository import Gio, GLib

DESKTOP = "org.freedesktop.portal.Desktop"
ROOT = "/org/freedesktop/portal/desktop"
REQUEST = "org.freedesktop.portal.Request"
SETTINGS = "org.freedesktop.portal.Settings"
CHOOSER = "org.freedesktop.portal.FileChooser"
BUS = "org.freedesktop.DBus"
BUS_PATH = "/org/freedesktop/DBus"
APPEARANCE = "org.freedesktop.appearance"
KEY = "color-scheme"


@dataclass(frozen=True)
class Ticket:
    owner: str
    path: str


class Scope:
    """One owner epoch. Never adopt a replacement through an old callback."""

    def __init__(self, owner):
        if not owner.startswith(":"):
            raise ValueError("need a unique bus name")
        self.owner = owner
        self.pending = None
        self.result = None
        self.scheme = None

    def retire(self, owner):
        if owner == self.owner:
            self.owner = None
            self.pending = self.result = self.scheme = None

    def begin(self, ticket):
        if not self.owner or ticket.owner != self.owner or self.pending is not None:
            raise RuntimeError("unavailable or busy")
        self.pending = ticket
        self.result = None

    def finish(self, ticket, result):
        if self.pending is None or self.pending != ticket or self.owner is None:
            return False
        self.pending = None
        self.result = result
        return True

    def setting(self, sender, namespace, key, value):
        if self.owner and sender == self.owner and (namespace, key) == (APPEARANCE, KEY):
            self.scheme = value


def call(bus, owner, path, interface, method, args, reply):
    return bus.call_sync(owner, path, interface, method, args,
                         GLib.VariantType.new(reply), Gio.DBusCallFlags.NO_AUTO_START,
                         8000, None).unpack()


def current_owner(bus, name=DESKTOP):
    args = GLib.Variant("(s)", (name,))
    present, = call(bus, BUS, BUS_PATH, BUS, "NameHasOwner", args, "(b)")
    if not present:
        return None
    return call(bus, BUS, BUS_PATH, BUS, "GetNameOwner", args, "(s)")[0]


class Portal:
    def __init__(self, bus, owner):
        self.bus = bus
        self.scope = Scope(owner)
        self.subscriptions = []
        self.watch(BUS, BUS, "NameOwnerChanged", BUS_PATH, DESKTOP, self.changed)
        self.watch(owner, SETTINGS, "SettingChanged", ROOT, APPEARANCE, self.setting)
        # Subscribe before OpenFile. The response can precede its method reply.
        self.watch(owner, REQUEST, "Response", None, None, self.response)
        try:
            self.ensure_owner()
        except Exception:
            self.disconnect()
            raise

    def watch(self, sender, interface, member, path, arg, callback):
        self.subscriptions.append(self.bus.signal_subscribe(
            sender, interface, member, path, arg, Gio.DBusSignalFlags.NONE, callback))

    def changed(self, bus, sender, path, interface, member, args, *_):
        name, old, new = args.unpack()
        if name == DESKTOP and old and old != new:
            self.scope.retire(old)

    def setting(self, bus, sender, path, interface, member, args, *_):
        if args.get_type_string() == "(ssv)":
            self.scope.setting(sender, *args.unpack())

    def response(self, bus, sender, path, interface, member, args, *_):
        ticket = Ticket(sender, path)
        if args.get_type_string() != "(ua{sv})" or ticket != self.scope.pending:
            return
        status, values = args.unpack()
        # No file consumption or path logging, even on unexpected success.
        result = (status, bool(values.get("uris")))
        self.scope.finish(ticket, result)

    def ensure_owner(self):
        owner = self.scope.owner
        if not owner or current_owner(self.bus) != owner:
            self.scope.retire(owner)
            raise RuntimeError("portal owner changed")
        return owner

    def read(self):
        owner = self.ensure_owner()
        value, = call(self.bus, owner, ROOT, SETTINGS, "ReadOne",
                      GLib.Variant("(ss)", (APPEARANCE, KEY)), "(v)")
        self.ensure_owner()
        return value

    def open(self):
        owner = self.ensure_owner()
        token = "meridian_" + token_hex(16)
        sender = self.bus.get_unique_name()[1:].replace(".", "_")
        ticket = Ticket(owner, f"{ROOT}/request/{sender}/{token}")
        self.scope.begin(ticket)
        options = {"handle_token": GLib.Variant("s", token)}
        try:
            path, = call(self.bus, owner, ROOT, CHOOSER, "OpenFile",
                         GLib.Variant("(ssa{sv})", ("", "Meridian · Choose artwork", options)),
                         "(o)")
            if path != ticket.path:
                raise RuntimeError("unexpected request handle")
            self.ensure_owner()
        except Exception:
            try:
                self.cancel(ticket)
            except GLib.Error as cleanup:
                # A rejected OpenFile or a dead service has no live request.
                print("Close after failed OpenFile:", cleanup)
            raise
        return ticket

    def cancel(self, ticket):
        # Disarm before Close. The portal need not emit Response for Close.
        if not self.scope.finish(ticket, "closed"):
            return False
        call(self.bus, ticket.owner, ticket.path, REQUEST, "Close", None, "()")
        return True

    def disconnect(self):
        try:
            if self.scope.pending:
                self.cancel(self.scope.pending)
        finally:
            self.scope.retire(self.scope.owner)
            for subscription in self.subscriptions:
                self.bus.signal_unsubscribe(subscription)
            self.subscriptions.clear()
