"""Live populated Relay trial driver over the unified `--agent` / `--agent-socket` CLI.

Stages a disposable Relay copy (populated by the real `relay.py` provider with
Ana Souza / Kenji Mori / Léa Martin conversations + disposable
`components/conversation-list.luau`) under `/tmp`, launches the real GPUI or
Rune `moonframe` binary with `--agent` or `--agent-socket`, and runs:
  1. Explain-only negative control (narrow 260 pt -> 0 proposals, zero leaks)
  2. Wide sidebar negative control (320 pt -> 0 offers, 0 proposals, zero leaks)
  3. Full journey: discover -> explain (v2 causal, zero conversation IDs) ->
     propose -> confirm.luau check -> reject -> conflict guard -> approve ->
     live reload verify -> selective undo -> exact source restore.
"""

from __future__ import annotations

import json
import os
import shutil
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
    RELAY_FORBIDDEN_WIRE_TOKENS,
    check_wire_privacy,
    wait_for_outcome,
    wait_until_ready,
)

REPO_ROOT = Path(__file__).resolve().parents[3]


class ReviewChannel:
    """Trusted host-only Unix socket for human review decisions (separate from --agent)."""

    def __init__(self, sock_path: Path) -> None:
        self.sock_path = sock_path
        self._server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._server.bind(str(sock_path))
        os.chmod(sock_path, 0o600)
        self._server.listen(1)
        self._server.settimeout(25.0)
        self._conn: socket.socket | None = None
        self._reader: Any = None

    def accept(self) -> None:
        conn, _ = self._server.accept()
        conn.settimeout(15.0)
        self._conn = conn
        self._reader = conn.makefile("r", encoding="utf-8")

    def send(self, command: dict[str, Any]) -> dict[str, Any]:
        assert self._conn is not None and self._reader is not None
        self._conn.sendall((json.dumps(command, separators=(",", ":")) + "\n").encode("utf-8"))
        line = self._reader.readline()
        if not line:
            raise RuntimeError(f"Review socket closed on {command}")
        return json.loads(line)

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


def stage_disposable_relay(scratch: Path, case_name: str, sidebar_width: int) -> tuple[Path, Path, Path]:
    """Create a disposable Relay copy + user profile under `/tmp`."""
    relay_dir = scratch / f"{case_name}-relay"
    shutil.copytree(REPO_ROOT / "examples" / "relay", relay_dir)
    # Set the initial sidebar pane width to test narrow (260 pt) vs wide control (320 pt).
    main_luau = relay_dir / "main.luau"
    src = main_luau.read_text(encoding="utf-8")
    target = 'ui.pane { size = 300, min = 240, max = 380, fixed = true, ui.mount "sidebar" }'
    replacement = f'ui.pane {{ size = {sidebar_width}, min = 240, max = 380, fixed = true, ui.mount "sidebar" }}'
    if target not in src:
        raise RuntimeError("Could not locate sidebar pane declaration in examples/relay/main.luau")
    main_luau.write_text(src.replace(target, replacement, 1), encoding="utf-8")

    # Place a disposable copy of conversation-list.luau inside the staged Relay copy
    # so `commit_reviewed` writes strictly inside `/tmp` and never touches repo files.
    comp_dir = relay_dir / "components"
    comp_dir.mkdir(exist_ok=True)
    comp_dst = comp_dir / "conversation-list.luau"
    shutil.copy2(REPO_ROOT / "app" / "components" / "conversation-list.luau", comp_dst)

    user_dir = scratch / f"{case_name}-user"
    user_dir.mkdir(parents=True, exist_ok=True)
    return relay_dir, user_dir, comp_dst


def _link_profile(binary: Path, user_dir: Path, relay_dir: Path, env: dict[str, str]) -> None:
    subprocess.run(
        [str(binary), "--user", str(user_dir), "app", "link", str(relay_dir), "--yes"],
        env=env,
        check=True,
        capture_output=True,
        text=True,
        timeout=20,
    )


def _wait_for_socket(path: Path, timeout_s: float = 15.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if path.exists():
            try:
                probe = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                probe.connect(str(path))
                probe.close()
                return
            except OSError:
                pass
        time.sleep(0.03)
    raise ProtocolError("timeout", f"Agent socket never appeared at {path}")


def _write_transcript(path: Path, entries: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8") as fh:
        for entry in entries:
            fh.write(json.dumps(entry, sort_keys=True) + "\n")


def _spawn_relay(
    binary: Path,
    scratch: Path,
    sock_dir: Path,
    case_name: str,
    *,
    sidebar_width: int,
    goal: str,
    transport: str,
    renderer: str,
) -> tuple[subprocess.Popen[str], ReviewChannel, PublicConnection, Path]:
    relay_dir, user_dir, comp_file = stage_disposable_relay(scratch, case_name, sidebar_width)
    short = case_name[:12]
    review_sock = sock_dir / f"{short}-r.sock"
    review = ReviewChannel(review_sock)
    data_home = scratch / f"{case_name}-data"
    state_home = scratch / f"{case_name}-state"
    data_home.mkdir(exist_ok=True)
    state_home.mkdir(exist_ok=True)

    env = dict(os.environ)
    env["XDG_DATA_HOME"] = str(data_home)
    env["XDG_STATE_HOME"] = str(state_home)
    env["MOONFRAME_AGENT_GOAL"] = goal
    env["MOONFRAME_AGENT_REVIEW_SOCKET"] = str(review_sock)
    _link_profile(binary, user_dir, relay_dir, env)

    cmd = [str(binary), "--user", str(user_dir), "--profile", "relay"]
    if renderer == "gpui":
        cmd.append("--background")
    agent_sock = sock_dir / f"{short}-a.sock"
    if transport == "socket":
        cmd.extend(["--agent-socket", str(agent_sock)])
    else:
        cmd.append("--agent")

    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE if transport == "stdio" else subprocess.DEVNULL,
        stdout=subprocess.PIPE if transport == "stdio" else subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
    )
    review.accept()
    if transport == "socket":
        _wait_for_socket(agent_sock, timeout_s=15.0)
        conn = PublicConnection.from_unix_socket(
            agent_sock,
            forbidden_tokens=RELAY_FORBIDDEN_WIRE_TOKENS,
        )
    else:
        conn = PublicConnection.from_process(
            proc,
            forbidden_tokens=RELAY_FORBIDDEN_WIRE_TOKENS,
        )
    return proc, review, conn, comp_file


def _shutdown(proc: subprocess.Popen[str], review: ReviewChannel, conn: PublicConnection) -> None:
    conn.close()
    review.close()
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


def run_relay_negative_control(
    binary: Path,
    scratch: Path,
    sock_dir: Path,
    out_dir: Path,
    *,
    renderer: str,
    transport: str,
    case_name: str,
    sidebar_width: int,
    goal: str,
    expect_offer: bool,
    backend: str,
    llm_cmd: str | None,
) -> dict[str, Any]:
    t0 = time.monotonic()
    proc, review, conn, _ = _spawn_relay(
        binary,
        scratch,
        sock_dir,
        case_name,
        sidebar_width=sidebar_width,
        goal=goal,
        transport=transport,
        renderer=renderer,
    )
    deadline = Timer(40, proc.kill)
    deadline.start()
    failures: list[str] = []
    diagnosis: dict[str, Any] = {}
    causal: dict[str, Any] = {}
    offer_present = False
    host_proposals = -1
    decision: dict[str, Any] = {}
    try:
        wait_until_ready(conn, timeout_s=20.0)
        turn = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
        status_after = conn.call({"method": "status"})
        diagnosis = turn["inspection"]["diagnosis"]
        causal = turn["inspection"].get("causal") or {}
        offer_present = turn["inspection"]["offer"] is not None
        host_proposals = status_after.get("proposal_count", -1)
        decision = turn["decision"]
        if turn["inspection"].get("scope") != "picked_layout":
            failures.append(f"expected picked_layout scope, got {turn['inspection'].get('scope')!r}")
        if offer_present != expect_offer:
            failures.append(f"expected offer_present={expect_offer}, got {offer_present}")
        if len(conn.proposal_calls()) != 0 or host_proposals != 0:
            failures.append(f"unnecessary proposal made (wire={len(conn.proposal_calls())}, host={host_proposals})")
        if decision.get("action") != "explain_only":
            failures.append(f"expected explain_only decision, got {decision!r}")
        if causal.get("version") != 2 or not causal.get("cause"):
            failures.append(f"expected v2 causal explanation, got {causal!r}")
    except (ProtocolError, RuntimeError, OSError) as err:
        failures.append(f"relay {renderer}/{transport} control error: {err}")
    finally:
        deadline.cancel()
        _shutdown(proc, review, conn)

    transcript_path = out_dir / f"relay-{renderer}-{transport}-{case_name}.jsonl"
    _write_transcript(transcript_path, conn.transcript)
    return {
        "case": case_name,
        "app": "relay",
        "renderer": renderer,
        "transport": transport,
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


def run_relay_full_journey(
    binary: Path,
    scratch: Path,
    sock_dir: Path,
    out_dir: Path,
    *,
    renderer: str,
    transport: str,
    case_name: str,
    goal: str,
    backend: str,
    llm_cmd: str | None,
) -> dict[str, Any]:
    t0 = time.monotonic()
    proc, review, conn, comp_file = _spawn_relay(
        binary,
        scratch,
        sock_dir,
        case_name,
        sidebar_width=260,
        goal=goal,
        transport=transport,
        renderer=renderer,
    )
    original_bytes = comp_file.read_text(encoding="utf-8")
    deadline = Timer(50, proc.kill)
    deadline.start()
    failures: list[str] = []
    stages: dict[str, Any] = {}
    try:
        wait_until_ready(conn, timeout_s=20.0)

        # 1. First proposal -> verify confirm.luau shell + zero leaks -> Reject.
        first = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
        stages["first_decision"] = first["decision"]
        stages["causal_version"] = (first["inspection"].get("causal") or {}).get("version")
        if not first["proposal"]:
            failures.append(f"first turn did not propose: {first['decision']}")
        else:
            summary_reply = review.send({"review": "summary"})
            if not summary_reply.get("pending"):
                failures.append(f"expected pending review summary: {summary_reply}")
            else:
                check_wire_privacy(summary_reply["summary"], RELAY_FORBIDDEN_WIRE_TOKENS)
                confirm_check = review.send({"review": "check_confirm_shell"})
                stages["confirm_shell"] = confirm_check
                if not confirm_check.get("rendered"):
                    failures.append(f"confirm.luau shell check failed: {confirm_check}")

            rej = review.send({"review": "reject"})
            if not rej.get("ok"):
                failures.append(f"reject failed: {rej}")
            first_out = wait_for_outcome(conn, first["proposal"], timeout_s=15.0)
            stages["first_outcome"] = first_out["status"]
            if first_out["status"] != "rejected":
                failures.append(f"expected rejected after reject, got {first_out}")
            if comp_file.read_text(encoding="utf-8") != original_bytes:
                failures.append("disk modified after reject")

            # 2. Second proposal -> disk conflict guard -> 0 writes, receipt state == conflict.
            second = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
            if not second["proposal"]:
                failures.append("second turn did not propose after reject")
            else:
                conflict = review.send({"review": "approve", "simulate_conflict": True})
                stages["conflict_reply"] = conflict
                if conflict.get("error") != "conflict":
                    failures.append(f"expected conflict guard error, got {conflict}")
                conflict_out = wait_for_outcome(conn, second["proposal"], timeout_s=15.0)
                stages["conflict_outcome"] = conflict_out["outcome"].get("state")
                if conflict_out["outcome"].get("state") != "conflict":
                    failures.append(f"expected conflict wire receipt, got {conflict_out}")
                if comp_file.read_text(encoding="utf-8") != original_bytes:
                    failures.append("disk modified after conflict")

            # 3. Third proposal -> Approve -> commit_reviewed -> live watcher reload verify.
            third = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
            if not third["proposal"]:
                failures.append("third turn did not propose after conflict")
            else:
                approved = review.send({"review": "approve"})
                if not approved.get("ok"):
                    failures.append(f"approve failed: {approved}")
                loaded = wait_for_outcome(conn, third["proposal"], timeout_s=20.0)
                stages["applied_status"] = loaded["status"]
                stages["applied_diagnosis"] = loaded.get("diagnosis")
                if loaded["status"] != "loaded":
                    failures.append(f"expected loaded after approve, got {loaded}")
                elif loaded["diagnosis"].get("minimum") != 280.0 or loaded["diagnosis"].get("kind") != "hidden":
                    failures.append(f"post-reload layout unexpected: {loaded['diagnosis']}")

                # 4. Selective undo -> Approve -> restore exact original bytes.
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
                    undo_approved = review.send({"review": "approve"})
                    if not undo_approved.get("ok"):
                        failures.append(f"undo approve failed: {undo_approved}")
                    undone = wait_for_outcome(conn, undo_turn["proposal"], timeout_s=20.0)
                    stages["undone_status"] = undone["status"]
                    stages["undone_diagnosis"] = undone.get("diagnosis")
                    if undone["status"] != "loaded":
                        failures.append(f"expected loaded after undo, got {undone}")
                    elif undone["diagnosis"].get("minimum") != 0.0 or undone["diagnosis"].get("kind") != "visible":
                        failures.append(f"post-undo layout unexpected: {undone['diagnosis']}")
                    if comp_file.read_text(encoding="utf-8") != original_bytes:
                        failures.append("selective undo did not restore exact original bytes")
    except (ProtocolError, RuntimeError, OSError) as err:
        failures.append(f"relay {renderer}/{transport} journey error: {err}")
    finally:
        deadline.cancel()
        _shutdown(proc, review, conn)

    transcript_path = out_dir / f"relay-{renderer}-{transport}-{case_name}.jsonl"
    _write_transcript(transcript_path, conn.transcript)
    return {
        "case": case_name,
        "app": "relay",
        "renderer": renderer,
        "transport": transport,
        "backend": backend,
        "goal": goal,
        "passed": not failures,
        "failures": failures,
        "stages": stages,
        "proposals": len(conn.proposal_calls()),
        "elapsed_ms": round((time.monotonic() - t0) * 1000.0, 2),
        "transcript": str(transcript_path),
    }


def run_suite_relay(
    binary: Path,
    out_dir: Path,
    *,
    renderer: str,
    transport: str = "stdio",
    backend: str = "heuristic",
    llm_cmd: str | None = None,
) -> list[dict[str, Any]]:
    out_dir.mkdir(parents=True, exist_ok=True)
    results: list[dict[str, Any]] = []
    # Keep disposable Relay files inside the platform temp dir (`std::env::temp_dir()`,
    # required by `commit_reviewed`), while keeping Unix socket paths short (<104 bytes on macOS).
    with (
        tempfile.TemporaryDirectory(
            prefix=f"mf-rl-{renderer[:2]}-", ignore_cleanup_errors=True
        ) as tmp,
        tempfile.TemporaryDirectory(
            prefix="mfs-", dir="/tmp", ignore_cleanup_errors=True
        ) as stmp,
    ):
        scratch = Path(tmp)
        sock_dir = Path(stmp)
        results.append(
            run_relay_negative_control(
                binary,
                scratch,
                sock_dir,
                out_dir,
                renderer=renderer,
                transport=transport,
                case_name="explain-only-narrow",
                sidebar_width=260,
                goal="Explain only. Leave the layout unchanged.",
                expect_offer=True,
                backend=backend,
                llm_cmd=llm_cmd,
            )
        )
        results.append(
            run_relay_negative_control(
                binary,
                scratch,
                sock_dir,
                out_dir,
                renderer=renderer,
                transport=transport,
                case_name="wide-control-320",
                sidebar_width=320,
                goal="Keep the time visible in a narrow sidebar.",
                expect_offer=False,
                backend=backend,
                llm_cmd=llm_cmd,
            )
        )
        results.append(
            run_relay_full_journey(
                binary,
                scratch,
                sock_dir,
                out_dir,
                renderer=renderer,
                transport=transport,
                case_name="full-journey-reject-conflict-approve-undo",
                goal="Keep the time visible in a narrow sidebar.",
                backend=backend,
                llm_cmd=llm_cmd,
            )
        )
    return results
