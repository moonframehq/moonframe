"""Disposable native hosts for the unscripted trial. Trusted side only."""

from __future__ import annotations

import json
import os
import shutil
import socket
import subprocess
import tempfile
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterator

from protocol import (
    FORBIDDEN_WIRE_TOKENS,
    RELAY_FORBIDDEN_WIRE_TOKENS,
    ProtocolError,
    PublicConnection,
    assert_advertised,
    wait_until_ready,
)
from relay_driver import REPO_ROOT, ReviewChannel, stage_disposable_relay


# A small, serializable provider input. Native directory snapshots contain
# VirtualList handles, which capture/collect.rs deliberately refuses to copy.
# The Explorer module, its event handling and its width decision are unchanged.
SAMPLE = {
    "available": True,
    "root": "Sample project",
    "path": "/sample",
    "dirs": {
        "": [
            {"name": "docs", "dir": True},
            {"name": "tests", "dir": True},
            {"name": "main.rs", "size": 12000},
            {"name": "keyboard-shortcuts-for-the-editor.json", "size": 8300},
            {"name": "pending.txt"},
        ],
        "docs": [{"name": "notes.txt", "size": 728}],
        "tests": [{"name": "case.rs", "size": 2500}],
    },
}


def replace_once(source: str, old: str, new: str) -> str:
    if source.count(old) != 1:
        raise RuntimeError("starter shell changed")
    return source.replace(old, new, 1)


def stage_starter(scratch: Path, width: int) -> tuple[Path, Path, Path]:
    root = scratch / "trialstarter"
    user = scratch / "user"
    user.mkdir()
    module = root / "mods/explorer/main.luau"
    module.parent.mkdir(parents=True)
    shutil.copy2(REPO_ROOT / "app/mods/explorer/main.luau", module)
    (root / "moonframe.toml").write_text(
        '[app]\nname = "trialstarter"\ntitle = "Starter trial"\n'
        "keep = []\nrequires = []\n",
        encoding="utf-8",
    )
    # Retain Starter's shell and styling, mount one real framed Files
    # instance and avoid starting a terminal, forge or feedback agent.
    shell = (REPO_ROOT / "app/main.luau").read_text(encoding="utf-8")
    shell = replace_once(
        shell,
        'tabbed { id = "main", show = "bar", viewer = "editor", '
        'start = "component:terminal", variant = tabs_look }',
        'ui.text { "Files", weight = "semibold" }',
    )
    for name in ("forge", "feedback"):
        shell = replace_once(shell, f'cell(ui.mount "{name}"),', "")
    shell = replace_once(
        shell,
        "ui.pane { size = 240, min = 160, max = 480, fixed = true, "
        'visible = state.left, surface = "sidebar", side "left" }',
        f"ui.pane {{ size = {width}, min = {width}, max = {width}, "
        'fixed = true, visible = state.left, surface = "sidebar", '
        'ui.mount { "explorer", id = "files", props = { framed = true, '
        f'id = "files", paneWidth = {width} }} }} }}',
    )
    (root / "main.luau").write_text(shell, encoding="utf-8")
    provider = root / "providers/files"
    provider.mkdir(parents=True)
    (provider / "provider.toml").write_text(
        'kind = "process"\ncommand = ["python3", "-B", "sample.py"]\n',
        encoding="utf-8",
    )
    # Publish exactly once. Expansion and selection live in Explorer itself.
    (provider / "sample.py").write_text(
        "import sys\n"
        f"print({json.dumps(SAMPLE, separators=(',', ':'))!r}, flush=True)\n"
        "for _ in sys.stdin:\n    pass\n",
        encoding="utf-8",
    )
    return root, user, module


def clean_environment(scratch: Path) -> dict[str, str]:
    # Do not inherit model keys, profile settings, launch directories,
    # agent goals, previous control sockets or capture hooks.
    env = {
        "PATH": os.environ.get("PATH", os.defpath),
        "LANG": "en_US.UTF-8",
        "PYTHONDONTWRITEBYTECODE": "1",
    }
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"):
        if key in os.environ:
            env[key] = os.environ[key]
    for key, folder in (
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CACHE_HOME", "cache"),
        ("MOONFRAME_FILES", "project"),
    ):
        path = scratch / folder
        path.mkdir()
        env[key] = str(path)
    # Keep the app inside the same platform temp root as the trusted host.
    env["TMPDIR"] = tempfile.gettempdir()
    return env


@dataclass(frozen=True)
class Work:
    selection: str
    folders: frozenset[str] = frozenset()

    def continued_from(self, previous: Work, app: str) -> bool:
        if not self.selection or self.selection == previous.selection:
            return False
        if app == "starter":
            return len(self.folders - previous.folders) >= 2
        return True


@dataclass
class Host:
    app: str
    conn: PublicConnection
    review: Any
    source: Path
    data: Path

    def work(self, inspection: dict[str, Any]) -> Work:
        if self.app == "relay":
            # Trusted observation of the disposable demo provider only.
            # No conversation identifiers go to the peer or evidence writer.
            path = self.data / "moonframe/relay/state.json"
            if path.is_symlink() or not path.is_file():
                raise ProtocolError("missing_work")
            if path.stat().st_size > 4 * 1024 * 1024:
                raise ProtocolError("invalid_work")
            state = json.loads(path.read_text(encoding="utf-8"))
            selected = state.get("selected")
            if not isinstance(selected, str) or not selected:
                raise ProtocolError("missing_work")
            if not any(row.get("id") == selected for row in state["conversations"]):
                raise ProtocolError("invalid_work")
            return Work(selected)

        request = {"method": "actions"}
        assert_advertised(inspection["description"], request)
        catalog = self.conn.call(request)
        if (
            catalog.get("owner") != inspection["picked"]["owner"]
            or catalog.get("revision") != inspection["revision"]
            or catalog.get("permission") != "read"
        ):
            raise ProtocolError("stale_work")
        selected = []
        opened = set()
        for item in catalog["actions"]:
            if item.get("ambiguous") is not False:
                raise ProtocolError("ambiguous_work")
            if item["action"] == "explorer.collapse":
                opened.add(item["id"])
            elif item["action"] == "explorer.select" and item["selected"]:
                selected.append(item["id"])
        if len(selected) != 1:
            raise ProtocolError("missing_work")
        return Work(selected[0], frozenset(opened))


@contextmanager
def native_host(binary: Path, app: str, width: int) -> Iterator[Host]:
    binary = binary.resolve(strict=True)
    with (
        tempfile.TemporaryDirectory(prefix="mf-trial-") as temp,
        tempfile.TemporaryDirectory(prefix="mf13-", dir="/tmp") as sockets,
    ):
        scratch = Path(temp).resolve()
        socket_dir = Path(sockets)
        env = clean_environment(scratch)
        if app == "starter":
            root, user, source = stage_starter(scratch, width)
            profile = "trialstarter"
            forbidden = FORBIDDEN_WIRE_TOKENS
        else:
            root, user, source = stage_disposable_relay(scratch, "trial", width)
            profile = "relay"
            forbidden = RELAY_FORBIDDEN_WIRE_TOKENS + (
                "thread:",
                "INLINE_TIME_MIN",
                "L\\u00e9a Martin",
            )
        if not source.resolve().is_relative_to(scratch):
            raise ProtocolError("outside_scratch")
        cwd = env["MOONFRAME_FILES"]
        subprocess.run(
            [str(binary), "--user", str(user), "app", "link", str(root), "--yes"],
            cwd=cwd,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=True,
            timeout=25,
        )
        review = ReviewChannel(socket_dir / "review")
        agent_socket = socket_dir / "host"
        env["MOONFRAME_AGENT_REVIEW_SOCKET"] = str(review.sock_path)
        proc = None
        conn = None
        try:
            proc = subprocess.Popen(
                [
                    str(binary),
                    "--user",
                    str(user),
                    "--profile",
                    profile,
                    "--agent-socket",
                    str(agent_socket),
                ],
                env=env,
                cwd=cwd,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            review.accept()
            # Rust binds its listener before connecting the review channel.
            # Remove both names before inviting the external client.
            review.sock_path.unlink()
            conn = PublicConnection.from_unix_socket(
                agent_socket, forbidden_tokens=forbidden
            )
            agent_socket.unlink()
            wait_until_ready(conn, timeout_s=25)
            yield Host(app, conn, review, source, Path(env["XDG_DATA_HOME"]))
        finally:
            if conn is not None:
                conn.close()
            review.close()
            if proc is not None and proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=5)


@contextmanager
def external_peer() -> Iterator[socket.socket]:
    """One bounded local connection. The trial never starts an agent."""
    with (
        tempfile.TemporaryDirectory(prefix="mf-peer-", dir="/tmp") as directory,
        socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener,
    ):
        path = Path(directory) / "public"
        listener.bind(str(path))
        path.chmod(0o600)
        listener.listen(1)
        listener.settimeout(300)
        print(f"External client socket: {path}", flush=True)
        connection, _ = listener.accept()
        path.unlink()
        listener.close()
        with connection:
            connection.settimeout(300)
            yield connection
