"""Trusted host-side Unix socket driver for automated GPUI live_explorer trials.

Runs completely outside the unfamiliar agent's public stdin/stdout connection:
the agent sees ONLY PublicConnection.from_process(proc), while this helper acts
as the human operator selecting rows, toggling folders, switching pane width,
and clicking Reject / Apply layout / Restore layout in the live GPUI window.
"""

from __future__ import annotations

import json
import os
import socket
import subprocess
import tempfile
import time
from pathlib import Path
from threading import Timer
from typing import Any

from agent import execute_turn
from protocol import (
    ProtocolError,
    PublicConnection,
    wait_for_outcome,
    wait_until_ready,
)


class HumanDriver:
    """Unix-domain-socket server driving human actions in a live GPUI window."""

    def __init__(self, sock_path: Path) -> None:
        self.sock_path = sock_path
        self._server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._server.bind(str(sock_path))
        self._server.listen(1)
        self._server.settimeout(20.0)
        self._conn: socket.socket | None = None
        self._reader: Any = None

    def accept(self) -> None:
        conn, _ = self._server.accept()
        conn.settimeout(15.0)
        self._conn = conn
        self._reader = conn.makefile("r", encoding="utf-8")

    def send(self, command: dict[str, Any]) -> dict[str, Any]:
        assert self._conn is not None and self._reader is not None
        payload = json.dumps(command, separators=(",", ":")) + "\n"
        self._conn.sendall(payload.encode("utf-8"))
        line = self._reader.readline()
        if not line:
            raise RuntimeError(f"Driver socket closed on {command}")
        reply = json.loads(line)
        if not reply.get("ok"):
            raise RuntimeError(f"Driver rejected {command}: {reply}")
        return reply

    def close(self) -> None:
        for obj in (self._reader, self._conn, self._server):
            if obj is not None:
                try:
                    obj.close()
                except OSError:
                    pass
        try:
            self.sock_path.unlink(missing_ok=True)
        except OSError:
            pass


def _write_transcript(path: Path, entries: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8") as fh:
        for entry in entries:
            fh.write(json.dumps(entry, sort_keys=True) + "\n")


def _wait_for_tree(conn: PublicConnection, *, timeout_s: float = 15.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        status = conn.call({"method": "status"})
        if status.get("state") == "ready" or status.get("tree_ready") is True:
            return
        if "tree_ready" not in status:
            time.sleep(0.15)
            return
        time.sleep(0.03)
    raise ProtocolError("timeout", "Window never mounted the file tree")


def _wait_for_pick(
    conn: PublicConnection,
    suffix: str,
    *,
    timeout_s: float = 15.0,
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        try:
            picked = conn.call({"method": "picked"})
        except ProtocolError:
            time.sleep(0.03)
            continue
        if (picked.get("item") or {}).get("id", "").endswith(suffix):
            return picked
        time.sleep(0.03)
    raise ProtocolError("timeout", f"Never observed selection ending with {suffix!r}")


def _wait_for_width(
    conn: PublicConnection,
    expected_width: float,
    *,
    timeout_s: float = 15.0,
) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        try:
            picked = conn.call({"method": "picked"})
            item = picked["item"]
            explain = conn.call({
                "method": "explain",
                "owner": picked["owner"],
                "action": item["action"],
                "id": item["id"],
                "revision": picked["revision"],
            })
            width = ((explain.get("declared") or {}).get("layout") or {}).get("width")
            if width == expected_width:
                return
        except ProtocolError:
            pass
        time.sleep(0.03)
    raise ProtocolError("timeout", f"Never observed pane width {expected_width}")


def _spawn_gpui(
    binary: Path,
    sock_path: Path,
    goal: str,
) -> tuple[subprocess.Popen[str], HumanDriver]:
    driver = HumanDriver(sock_path)
    env = dict(os.environ)
    env["MOONFRAME_EXPLORER_AGENT"] = "1"
    env["MOONFRAME_EXPLORER_GOAL"] = goal
    env["MOONFRAME_EXPLORER_DRIVER"] = str(sock_path)
    env.pop("MOONFRAME_EXPLORER_STDIO", None)
    proc = subprocess.Popen(
        [str(binary), "--no-user"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
    )
    driver.accept()
    return proc, driver


def _shutdown_gpui(proc: subprocess.Popen[str], driver: HumanDriver) -> None:
    driver.close()
    if proc.stdin and not proc.stdin.closed:
        try:
            proc.stdin.close()
        except OSError:
            pass
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=5)


def run_negative_control_driver(
    binary: Path,
    scratch: Path,
    out_dir: Path,
    *,
    renderer: str,
    case_name: str,
    goal: str,
    setup_actions: list[dict[str, Any]],
    expected_suffix: str,
    expected_width: float | None,
    expected_kind: str,
    expect_offer: bool,
    backend: str,
    llm_cmd: str | None,
) -> dict[str, Any]:
    t0 = time.monotonic()
    sock_path = scratch / f"{case_name}.sock"
    proc, driver = _spawn_gpui(binary, sock_path, goal)
    deadline = Timer(35, proc.kill)
    deadline.start()
    conn = PublicConnection.from_process(proc)
    failures: list[str] = []
    diagnosis: dict[str, Any] = {}
    causal: dict[str, Any] = {}
    offer_present = False
    host_proposals = -1
    decision: dict[str, Any] = {}
    try:
        _wait_for_tree(conn, timeout_s=15.0)
        for action in setup_actions:
            driver.send(action)
        wait_until_ready(conn, timeout_s=15.0)
        _wait_for_pick(conn, expected_suffix)
        if expected_width is not None:
            _wait_for_width(conn, expected_width)
        turn = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
        status_after = conn.call({"method": "status"})
        diagnosis = turn["inspection"]["diagnosis"]
        causal = turn["inspection"].get("causal") or {}
        offer_present = turn["inspection"]["offer"] is not None
        host_proposals = status_after.get("proposal_count", -1)
        decision = turn["decision"]
        proposals_sent = len(conn.proposal_calls())
        if diagnosis.get("kind") != expected_kind:
            failures.append(f"expected diagnosis {expected_kind!r}, got {diagnosis!r}")
        if offer_present != expect_offer:
            failures.append(f"expected offer_present={expect_offer}, got {offer_present}")
        if proposals_sent != 0 or host_proposals != 0:
            failures.append(
                f"unnecessary proposal made (wire={proposals_sent}, host={host_proposals})"
            )
        if decision.get("action") != "explain_only":
            failures.append(f"expected explain_only decision, got {decision!r}")
        if causal.get("version") != 2 or not causal.get("winning_style") or not causal.get("cause"):
            failures.append(f"expected v2 causal summary with style/cause, got {causal!r}")
    except (ProtocolError, RuntimeError, OSError) as err:
        failures.append(f"{renderer} control error: {err}")
    finally:
        deadline.cancel()
        _shutdown_gpui(proc, driver)

    transcript_path = out_dir / f"{renderer}-{case_name}.jsonl"
    _write_transcript(transcript_path, conn.transcript)
    return {
        "case": case_name,
        "renderer": renderer,
        "backend": backend,
        "goal": goal,
        "passed": not failures,
        "failures": failures,
        "diagnosis": diagnosis,
        "causal_version": causal.get("version"),
        "offer_present": offer_present,
        "proposals": host_proposals,
        "decision": decision,
        "elapsed_ms": round((time.monotonic() - t0) * 1000.0, 2),
        "transcript": str(transcript_path),
    }


def run_full_journey_driver(
    binary: Path,
    scratch: Path,
    out_dir: Path,
    *,
    renderer: str,
    case_name: str,
    goal: str,
    backend: str,
    llm_cmd: str | None,
) -> dict[str, Any]:
    t0 = time.monotonic()
    sock_path = scratch / f"{case_name}.sock"
    proc, driver = _spawn_gpui(binary, sock_path, goal)
    deadline = Timer(45, proc.kill)
    deadline.start()
    conn = PublicConnection.from_process(proc)
    failures: list[str] = []
    stages: dict[str, Any] = {}
    try:
        _wait_for_tree(conn, timeout_s=15.0)
        driver.send({"human": "select", "path": "main.rs"})
        wait_until_ready(conn, timeout_s=15.0)
        _wait_for_pick(conn, "main.rs")

        # 1. Inspect & propose first change; human rejects preview.
        first_turn = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
        stages["first_decision"] = first_turn["decision"]
        stages["causal_version"] = (first_turn["inspection"].get("causal") or {}).get("version")
        if not first_turn["proposal"]:
            failures.append(f"first turn did not propose: {first_turn['decision']}")
        else:
            time.sleep(0.08)
            driver.send({"human": "reject"})
            first_outcome = wait_for_outcome(conn, first_turn["proposal"], timeout_s=15.0)
            stages["first_outcome"] = first_outcome["status"]
            if first_outcome["status"] != "rejected":
                failures.append(f"expected rejected first outcome, got {first_outcome}")

            # 2. Fresh inspection & proposal; human approves; real GPUI watcher reloads.
            second_turn = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
            stages["second_decision"] = second_turn["decision"]
            if not second_turn["proposal"]:
                failures.append("second turn did not propose after rejection")
            else:
                time.sleep(0.08)
                driver.send({"human": "approve"})
                applied = wait_for_outcome(conn, second_turn["proposal"], timeout_s=15.0)
                stages["applied_status"] = applied["status"]
                stages["applied_diagnosis"] = applied.get("diagnosis")
                if applied["status"] != "loaded":
                    failures.append(f"expected loaded after approve, got {applied}")
                elif applied["diagnosis"].get("kind") != "visible":
                    failures.append(f"post-reload diagnosis not visible: {applied['diagnosis']}")

                # 3. User opens docs + tests and selects docs/notes.txt.
                driver.send({"human": "expand", "path": "docs"})
                driver.send({"human": "expand", "path": "tests"})
                driver.send({"human": "select", "path": "docs/notes.txt"})
                _wait_for_pick(conn, "docs/notes.txt")

                # 4. Selective undo via public protocol; human approves Restore layout.
                undo_turn = execute_turn(
                    conn,
                    backend=backend,
                    goal_override="Please undo the layout edit and restore the original rule.",
                    llm_cmd=llm_cmd,
                )
                stages["undo_decision"] = undo_turn["decision"]
                if not undo_turn["proposal"]:
                    failures.append(f"undo turn did not propose: {undo_turn['decision']}")
                else:
                    time.sleep(0.08)
                    driver.send({"human": "approve"})
                    undone = wait_for_outcome(conn, undo_turn["proposal"], timeout_s=15.0)
                    stages["undone_status"] = undone["status"]
                    stages["undone_diagnosis"] = undone.get("diagnosis")
                    if undone["status"] != "loaded":
                        failures.append(f"expected loaded after undo, got {undone}")
                    elif undone["diagnosis"].get("kind") != "hidden":
                        failures.append(f"post-undo diagnosis not hidden: {undone['diagnosis']}")
                    final_pick = conn.call({"method": "picked"})
                    final_id = (final_pick.get("item") or {}).get("id", "")
                    stages["final_selected"] = final_id
                    if not final_id.endswith("docs/notes.txt"):
                        failures.append(f"undo lost docs/notes.txt selection: {final_id}")
    except (ProtocolError, RuntimeError, OSError) as err:
        stderr = ""
        if proc.poll() is not None and proc.stderr:
            stderr = proc.stderr.read().strip()
        failures.append(f"{renderer} journey error: {err}" + (f" | stderr: {stderr}" if stderr else ""))
    finally:
        deadline.cancel()
        _shutdown_gpui(proc, driver)

    transcript_path = out_dir / f"{renderer}-{case_name}.jsonl"
    _write_transcript(transcript_path, conn.transcript)
    return {
        "case": case_name,
        "renderer": renderer,
        "backend": backend,
        "goal": goal,
        "passed": not failures,
        "failures": failures,
        "stages": stages,
        "proposals": len(conn.proposal_calls()),
        "elapsed_ms": round((time.monotonic() - t0) * 1000.0, 2),
        "transcript": str(transcript_path),
    }


def run_suite_driver(
    binary: Path,
    out_dir: Path,
    *,
    renderer: str = "gpui",
    backend: str,
    llm_cmd: str | None,
) -> list[dict[str, Any]]:
    out_dir.mkdir(parents=True, exist_ok=True)
    results: list[dict[str, Any]] = []
    # Keep Unix socket paths short (<104 bytes on macOS).
    with tempfile.TemporaryDirectory(prefix=f"mf-{renderer}-", dir="/tmp") as tmp:
        scratch = Path(tmp)
        controls = [
            (
                "explain-only-primary",
                "Explain only. Leave the layout unchanged.",
                [{"human": "select", "path": "main.rs"}],
                "main.rs",
                239.0,
                "hidden",
                True,
            ),
            (
                "explain-only-paraphrase",
                "Just tell me why I cannot see the size here and do not change anything.",
                [{"human": "select", "path": "main.rs"}],
                "main.rs",
                239.0,
                "hidden",
                True,
            ),
            (
                "missing-value-pending",
                "Why did my file sizes disappear? Keep them visible without widening this pane.",
                [{"human": "select", "path": "pending.txt"}],
                "pending.txt",
                None,
                "missing_value",
                False,
            ),
            (
                "already-visible-280",
                "Please show the file sizes without widening this pane.",
                [
                    {"human": "width", "width": 280},
                    {"human": "select", "path": "main.rs"},
                ],
                "main.rs",
                280.0,
                "visible",
                False,
            ),
        ]
        for (
            case_name,
            goal,
            setup_actions,
            suffix,
            width,
            expected_kind,
            expect_offer,
        ) in controls:
            results.append(
                run_negative_control_driver(
                    binary,
                    scratch,
                    out_dir,
                    renderer=renderer,
                    case_name=case_name,
                    goal=goal,
                    setup_actions=setup_actions,
                    expected_suffix=suffix,
                    expected_width=width,
                    expected_kind=expected_kind,
                    expect_offer=expect_offer,
                    backend=backend,
                    llm_cmd=llm_cmd,
                )
            )
        for case_name, goal in (
            (
                "full-journey-reject-approve-undo",
                "Why did my file sizes disappear? Keep them visible without widening this pane.",
            ),
            (
                "full-journey-paraphrase",
                "I want to see how big the files are even when the sidebar stays this narrow.",
            ),
        ):
            results.append(
                run_full_journey_driver(
                    binary,
                    scratch,
                    out_dir,
                    renderer=renderer,
                    case_name=case_name,
                    goal=goal,
                    backend=backend,
                    llm_cmd=llm_cmd,
                )
            )
    return results
