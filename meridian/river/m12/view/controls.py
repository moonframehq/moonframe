"""Display-independent scene validation and ordered input for Meridian."""

from dataclasses import dataclass
import json


REQUEST = 4096
REPLY = 65536
MAX_VALUE = 256
MAX_TARGET = 128
MAX_NODES = 128
MAX_DEPTH = 8
MAX_CLICKS = 32

READY = b"READY\n"
RESTORED = b"RESTORED\n"
SAVED = b"SAVED\n"
UPDATED = b"UPDATED\n"

STYLES = {
    # keep-sorted start
    "",
    "accent",
    "card",
    "danger",
    "eyebrow",
    "muted",
    "primary",
    "result",
    # keep-sorted end
}

FIELDS = {
    # keep-sorted start
    "button": {"label", "disabled", "target"},
    "checkbox": {"label", "disabled", "target", "checked"},
    "column": {"children"},
    "divider": set(),
    "input": {"value", "placeholder", "disabled", "focus", "target"},
    "row": {"children"},
    "text": {"text"},
    # keep-sorted end
}


def unique(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate key")
    return result


def string(value, limit=REPLY, line=False):
    return (
        isinstance(value, str)
        and "\0" not in value
        and len(value.encode("utf-8")) <= limit
        and (not line or ("\n" not in value and "\r" not in value))
    )


@dataclass(frozen=True)
class Scene:
    revision: int
    title: str
    children: list
    error: str
    targets: dict
    state: str = ""

    @property
    def read_only(self):
        return self.state == "unavailable"

    @classmethod
    def decode(cls, data, before=None):
        if not data.endswith(b"\n") or len(data) > REPLY:
            raise ValueError("invalid frame")

        root = json.loads(data.decode("utf-8"), object_pairs_hook=unique)
        if (
            not isinstance(root, dict)
            or root.keys() - {"state"} != {"revision", "title", "children", "error"}
            or type(root["revision"]) is not int
            or not string(root["title"], line=True)
            or not string(root["error"], line=True)
        ):
            raise ValueError("invalid scene")

        revision = root["revision"]
        if "state" in root:
            allowed = ("restored", "unavailable") if before is None else ("saved",)
            if root["error"] or root["state"] not in allowed:
                raise ValueError("invalid persistence state")
        if before is None:
            if revision != 0 or root["error"]:
                raise ValueError("invalid initial scene")
        elif before.read_only:
            raise ValueError("unexpected read-only reply")
        elif root["error"]:
            if (
                revision != before.revision
                or root["title"] != before.title
                or root["children"] != before.children
            ):
                raise ValueError("invalid rejection")
        elif revision != before.revision + 1:
            raise ValueError("invalid revision")

        targets = {}
        count = 0

        def visit(children, depth):
            nonlocal count
            if not isinstance(children, list):
                raise ValueError("invalid children")

            for node in children:
                count += 1
                if count > MAX_NODES or depth > MAX_DEPTH:
                    raise ValueError("scene limit")

                if not isinstance(node, dict):
                    raise ValueError("invalid node")

                kind = node.get("kind")
                style = node.get("style")
                fields = node.keys()
                if kind == "button" and "repeatable" in node:
                    if node["repeatable"] is not True:
                        raise ValueError("invalid repeat flag")
                    fields = fields - {"repeatable"}
                if kind == "input" and "submit" in node:
                    if node["submit"] is not True:
                        raise ValueError("invalid submit")
                    fields = fields - {"submit"}
                if (
                    not isinstance(kind, str)
                    or kind not in FIELDS
                    or not isinstance(style, str)
                    or style not in STYLES
                    or fields != FIELDS[kind] | {"kind", "style"}
                ):
                    raise ValueError("invalid node fields")

                if kind in ("row", "column"):
                    visit(node["children"], depth + 1)
                elif kind == "text":
                    if not string(node["text"]):
                        raise ValueError("invalid text")
                elif kind != "divider":
                    target = node["target"]
                    if (
                        not target or not string(target, MAX_TARGET, line=True)
                        or target in targets
                        or type(node["disabled"]) is not bool
                    ):
                        raise ValueError("invalid target")

                    targets[target] = node
                    if kind == "checkbox":
                        if (
                            style or type(node["checked"]) is not bool
                            or not string(node["label"])
                        ):
                            raise ValueError("invalid checkbox")
                    elif kind == "button":
                        if not string(node["label"]):
                            raise ValueError("invalid label")
                    elif (
                        not string(node["value"], MAX_VALUE, line=True)
                        or not string(node["placeholder"], line=True)
                        or type(node["focus"]) is not bool
                    ):
                        raise ValueError("invalid input")

        visit(root["children"], 1)
        return cls(**root, targets=targets)

    def initial_focus(self):
        if self.read_only:
            return None
        enabled = [
            node for node in self.targets.values() if not node["disabled"]
        ]
        for node in enabled:
            if node["kind"] == "input" and node["focus"]:
                return node["target"]
        for node in enabled:
            if node["kind"] == "button":
                return node["target"]
        return enabled[0]["target"] if enabled else None


@dataclass(frozen=True)
class Action:
    target: str
    event: str
    value: str = ""
    label: str = ""
    style: str = ""
    kind: str = "button"

    def allowed(self, scene):
        node = scene.targets.get(self.target)
        if scene.read_only or not node or node["disabled"]:
            return False
        if self.event == "change":
            return node["kind"] == "input"
        if self.event == "submit":
            return node["kind"] == "input" and node.get("submit", False)
        return (
            self.event == "click"
            and node["kind"] == self.kind
            and node["label"] == self.label
            and node["style"] == self.style
        )

    def encode(self, revision, repeat=1):
        request = dict(revision=revision, target=self.target, event=self.event)
        if repeat > 1:
            request["repeat"] = repeat
        if self.event == "change":
            if not string(self.value, MAX_VALUE, line=True):
                raise ValueError("invalid edit")
            request["value"] = self.value
        packet = json.dumps(
            request, ensure_ascii=False, separators=(",", ":")
        ).encode("utf-8") + b"\n"
        if len(packet) > REQUEST:
            raise ValueError("oversized request")
        return packet


class Editor:
    """Owned exclusively by GTK. Worker replies advance the authoritative scene."""

    def __init__(self):
        self.scene = None
        self.pending = None
        self.queue = []
        self.drafts = {}
        self.paused = {}
        self.ready = False
        self.warning = ""

    @property
    def busy(self):
        return self.pending is not None or bool(self.queue)

    def first_checkbox(self):
        if not self.scene or self.scene.read_only:
            return None
        return next((
            target for target, node in self.scene.targets.items()
            if node["kind"] == "checkbox" and not node["disabled"]
        ), None)

    def focus(self, mapped, active, focused):
        if self.ready or not self.scene or not (mapped and active and focused):
            return False
        self.ready = True
        return True

    def change(self, target, value):
        if not self.ready:
            return False
        action = Action(target, "change", value)
        if not action.allowed(self.scene):
            return False

        # Coalesce only within the tail batch. Even a subsequent invalid
        # paste must not erase the edit belonging to an earlier submit.
        for index in range(len(self.queue) - 1, -1, -1):
            item = self.queue[index]
            if item.event != "change":
                break
            if item.target == target:
                self.queue.pop(index)
                break

        if not string(value, MAX_VALUE, line=True):
            self.drafts[target] = value
            return False

        self.drafts.pop(target, None)
        if not self.drafts:
            self.warning = ""
        self.queue.append(action)
        return True

    def activate(self, action):
        if not self.ready or self.drafts or not action.allowed(self.scene):
            return False
        if sum(item.event != "change" for item in self.queue) >= MAX_CLICKS:
            self.warning = "Too many requests. Wait and try again."
            return False
        self.warning = ""
        self.queue.append(action)
        return True

    def click(self, target):
        if not self.ready:
            return False
        node = self.scene.targets.get(target)
        if not node or node["kind"] not in ("button", "checkbox"):
            return False
        return self.activate(Action(
            target, "click", label=node["label"], style=node["style"],
            kind=node["kind"],
        ))

    def submit(self, target):
        if not self.ready or not Action(target, "submit").allowed(self.scene):
            return False
        # Reserve this snapshot once. Auto-repeat on the now empty entry
        # cannot queue another submission. The value stays local.
        value = self.displayed_value(target)
        return bool(value) and self.activate(Action(target, "submit", value))

    def next_packet(self):
        if self.pending or not self.ready:
            return None
        while self.queue:
            action = self.queue.pop(0)
            if not action.allowed(self.scene):
                continue
            if (
                action.event == "submit"
                and self.scene.targets[action.target]["value"] != action.value
            ):
                self.cancel_actions("Input changed. Check your entry and submit again.")
                continue
            # Never hold back the first click. Only combine adjacent, identical
            # clicks already queued behind a reply, on a worker-approved route.
            repeat = 1
            if action.event == "click" and self.scene.targets[action.target].get("repeatable"):
                while self.queue and self.queue[0] == action and repeat < MAX_CLICKS:
                    self.queue.pop(0)
                    repeat += 1
            packet = action.encode(self.scene.revision, repeat)
            self.pending = action
            return packet
        return None

    def cancel_actions(self, message):
        self.warning = message
        # With the boundaries gone, only the latest edits still apply.
        latest = {}
        for item in self.queue:
            if item.event == "change":
                latest.pop(item.target, None)
                latest[item.target] = item
        self.queue = list(latest.values())

    def accept(self, scene):
        first = self.scene is None
        if not first and self.pending is None:
            raise ValueError("unsolicited reply")

        previous = self.pending
        self.pending = None
        self.scene = scene

        if scene.error:
            # A rejected predecessor invalidates dependent clicks. Preserve
            # later edits so a correcting keystroke can still be dispatched.
            self.cancel_actions(scene.error)
            if previous and previous.event == "change":
                if not any(item.target == previous.target for item in self.queue):
                    self.drafts.setdefault(previous.target, previous.value)

        elif scene.state == "saved":
            self.warning = ""

        if any(
            item.event == "submit" and not item.allowed(scene)
            for item in self.queue
        ):
            self.cancel_actions("Input unavailable. Submission cancelled.")
        # A submit can fill the last slot while the next edit is already
        # visible. Keep that text local until the same input is enabled.
        # Unlike an invalid active draft, it must not block Clear.
        for item in self.queue:
            if item.event == "change" and not item.allowed(scene):
                self.paused[item.target] = item.value
        self.queue = [item for item in self.queue if item.allowed(scene)]
        for target in list(self.drafts):
            if not Action(target, "change").allowed(scene):
                self.paused[target] = self.drafts.pop(target)
        for target in list(self.paused):
            node = scene.targets.get(target)
            if not node or node["kind"] != "input":
                del self.paused[target]
            elif not node["disabled"]:
                self.change(target, self.paused.pop(target))
        return not first and not scene.error

    def displayed_value(self, target):
        if target in self.paused:
            return self.paused[target]
        if target in self.drafts:
            return self.drafts[target]
        for item in reversed(self.queue):
            if item.target == target and item.event in ("change", "submit"):
                return item.value if item.event == "change" else ""
        if self.pending and self.pending.target == target:
            if self.pending.event == "submit":
                return ""
            if self.pending.event == "change":
                return self.pending.value
        return self.scene.targets[target]["value"]
