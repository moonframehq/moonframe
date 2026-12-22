"""Repeatable unfamiliar-agent evaluation harness for live_explorer (Rune & GPUI).

Modes:
  - suite: run automated negative controls (explain-only, missing value,
    already-visible) and the full reject -> approve -> verify -> work ->
    selective-undo journey against a real Rune live_explorer process (plus
    optional GPUI verification), saving NDJSON transcripts and snapshots.
  - live: launch a live GPUI or Rune window with MOONFRAME_EXPLORER_AGENT=1
    and connect an interactive terminal or LLM agent over the public protocol.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from threading import Timer
from typing import Any

from agent import execute_turn, interactive_loop
from gpui_driver import run_suite_driver
from protocol import (
    PublicConnection,
    ProtocolError,
    RELAY_FORBIDDEN_WIRE_TOKENS,
    wait_for_outcome,
    wait_until_ready,
)
from relay_driver import run_suite_relay

# Layout coordinates for examples/live-explorer/main.luau at 920x540 (connected=true).
# Left sidebar tree rows (root + search + 5 initial rows):
PT_DOCS = (60, 105)
PT_TESTS_AFTER_DOCS = (60, 153)
PT_NOTES_AFTER_DOCS = (65, 128)
PT_MAIN_RS = (70, 152)
PT_PENDING_TXT = (70, 200)
# Top-right width toggle "280":
PT_WIDTH_280 = (878, 36)
# Preview buttons when connected=true (Apply/Restore layout, Reject):
PT_APPROVE = (310, 440)
PT_REJECT = (391, 440)


def _write_transcript(path: Path, entries: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8") as fh:
        for entry in entries:
            fh.write(json.dumps(entry, sort_keys=True) + "\n")


def _spawn_rune(
    binary: Path,
    scratch: Path,
    out_dir: Path,
    case_name: str,
    events: list[dict[str, Any]],
    goal: str,
    frames: int,
) -> tuple[subprocess.Popen[str], Path]:
    script_path = scratch / f"{case_name}.script.json"
    snap_path = out_dir / f"rune-{case_name}.png"
    script_path.write_text(json.dumps(events), encoding="utf-8")
    env = dict(os.environ)
    env["XDG_STATE_HOME"] = str(scratch / f"{case_name}-state")
    env["MOONFRAME_EXPLORER_AGENT"] = "1"
    env["MOONFRAME_EXPLORER_GOAL"] = goal
    env.pop("MOONFRAME_EXPLORER_STDIO", None)
    cmd = [
        str(binary),
        "--no-user",
        "--snap",
        str(snap_path),
        "--size",
        "920x540",
        "--scale",
        "1",
        "--script",
        str(script_path),
        "--at",
        str(frames),
    ]
    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
    )
    return proc, snap_path


def run_negative_control_rune(
    binary: Path,
    scratch: Path,
    out_dir: Path,
    *,
    case_name: str,
    goal: str,
    events: list[dict[str, Any]],
    expected_kind: str,
    expect_offer: bool,
    backend: str,
    llm_cmd: str | None,
) -> dict[str, Any]:
    t0 = time.monotonic()
    proc, snap_path = _spawn_rune(binary, scratch, out_dir, case_name, events, goal, frames=20)
    deadline = Timer(30, proc.kill)
    deadline.start()
    conn = PublicConnection.from_process(proc)
    try:
        wait_until_ready(conn, timeout_s=15.0)
        turn = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
        status_after = conn.call({"method": "status"})
        assert proc.stdin is not None
        proc.stdin.close()
        rc = proc.wait(timeout=15)
        stderr = proc.stderr.read() if proc.stderr else ""
    finally:
        deadline.cancel()
        if proc.poll() is None:
            proc.kill()

    transcript_path = out_dir / f"rune-{case_name}.jsonl"
    _write_transcript(transcript_path, conn.transcript)

    diagnosis = turn["inspection"]["diagnosis"]
    causal = turn["inspection"].get("causal") or {}
    offer_present = turn["inspection"]["offer"] is not None
    proposals_sent = len(conn.proposal_calls())
    host_proposals = status_after.get("proposal_count", -1)
    failures: list[str] = []
    if rc != 0:
        failures.append(f"rune exited with {rc}: {stderr.strip()}")
    if diagnosis.get("kind") != expected_kind:
        failures.append(f"expected diagnosis {expected_kind!r}, got {diagnosis!r}")
    if offer_present != expect_offer:
        failures.append(f"expected offer_present={expect_offer}, got {offer_present}")
    if proposals_sent != 0 or host_proposals != 0:
        failures.append(
            f"unnecessary proposal made (wire={proposals_sent}, host={host_proposals})"
        )
    if turn["decision"]["action"] != "explain_only":
        failures.append(f"expected explain_only decision, got {turn['decision']!r}")
    if causal.get("version") != 2 or not causal.get("winning_style") or not causal.get("cause"):
        failures.append(f"expected v2 causal summary with style/cause, got {causal!r}")
    if not snap_path.is_file():
        failures.append("snapshot png was not produced")

    return {
        "case": case_name,
        "renderer": "rune",
        "backend": backend,
        "goal": goal,
        "passed": not failures,
        "failures": failures,
        "diagnosis": diagnosis,
        "causal_version": causal.get("version"),
        "offer_present": offer_present,
        "proposals": host_proposals,
        "decision": turn["decision"],
        "elapsed_ms": round((time.monotonic() - t0) * 1000.0, 2),
        "transcript": str(transcript_path),
        "snapshot": str(snap_path),
    }


def run_suite_rune(
    binary: Path,
    out_dir: Path,
    *,
    backend: str,
    llm_cmd: str | None,
) -> list[dict[str, Any]]:
    out_dir.mkdir(parents=True, exist_ok=True)
    results: list[dict[str, Any]] = []
    with tempfile.TemporaryDirectory(prefix="mf-agent-trial-") as tmp:
        scratch = Path(tmp)
        controls = [
            (
                "explain-only-primary",
                "Explain only. Leave the layout unchanged.",
                [{"t": 2, "type": "tap", "x": PT_MAIN_RS[0], "y": PT_MAIN_RS[1]}],
                "hidden",
                True,
            ),
            (
                "explain-only-paraphrase",
                "Just tell me why I cannot see the size here and do not change anything.",
                [{"t": 2, "type": "tap", "x": PT_MAIN_RS[0], "y": PT_MAIN_RS[1]}],
                "hidden",
                True,
            ),
            (
                "missing-value-pending",
                "Why did my file sizes disappear? Keep them visible without widening this pane.",
                [{"t": 2, "type": "tap", "x": PT_PENDING_TXT[0], "y": PT_PENDING_TXT[1]}],
                "missing_value",
                False,
            ),
            (
                "already-visible-280",
                "Please show the file sizes without widening this pane.",
                [
                    {"t": 2, "type": "tap", "x": PT_WIDTH_280[0], "y": PT_WIDTH_280[1]},
                    {"t": 4, "type": "tap", "x": PT_MAIN_RS[0], "y": PT_MAIN_RS[1]},
                ],
                "visible",
                False,
            ),
        ]
        for case_name, goal, events, expected_kind, expect_offer in controls:
            results.append(
                run_negative_control_rune(
                    binary,
                    scratch,
                    out_dir,
                    case_name=case_name,
                    goal=goal,
                    events=events,
                    expected_kind=expected_kind,
                    expect_offer=expect_offer,
                    backend=backend,
                    llm_cmd=llm_cmd,
                )
            )

        # Full E2E reject -> fresh approve -> reload verify -> folder navigation -> undo.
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
                run_full_journey_rune(
                    binary,
                    scratch,
                    out_dir,
                    case_name=case_name,
                    goal=goal,
                    backend=backend,
                    llm_cmd=llm_cmd,
                )
            )
    return results


def run_full_journey_rune(
    binary: Path,
    scratch: Path,
    out_dir: Path,
    *,
    case_name: str,
    goal: str,
    backend: str,
    llm_cmd: str | None,
) -> dict[str, Any]:
    """Drive Rune with scripted user clicks while the unfamiliar agent operates live."""
    t0 = time.monotonic()
    # Timeline in Rune virtual frames:
    #   t=2:  user selects main.rs
    #   (agent inspects & submits first proposal -> preview appears)
    #   t=10: user clicks Reject on first preview
    #   (agent observes denied & submits fresh proposal -> preview appears)
    #   t=20: user clicks Apply layout on second preview
    #   (workspace reloads; agent verifies post-reload explain)
    #   t=32: user expands docs
    #   t=35: user expands tests
    #   t=38: user selects docs/notes.txt
    #   (agent inspects undo offer & proposes undo)
    #   t=48: user clicks Restore layout
    #   (workspace reloads; agent verifies post-undo explain)
    events = [
        {"t": 2, "type": "tap", "x": PT_MAIN_RS[0], "y": PT_MAIN_RS[1]},
        {"t": 10, "type": "tap", "x": PT_REJECT[0], "y": PT_REJECT[1]},
        {"t": 20, "type": "tap", "x": PT_APPROVE[0], "y": PT_APPROVE[1]},
        {"t": 32, "type": "tap", "x": PT_DOCS[0], "y": PT_DOCS[1]},
        {"t": 35, "type": "tap", "x": PT_TESTS_AFTER_DOCS[0], "y": PT_TESTS_AFTER_DOCS[1]},
        {"t": 38, "type": "tap", "x": PT_NOTES_AFTER_DOCS[0], "y": PT_NOTES_AFTER_DOCS[1]},
        {"t": 48, "type": "tap", "x": PT_APPROVE[0], "y": PT_APPROVE[1]},
    ]
    proc, snap_path = _spawn_rune(binary, scratch, out_dir, case_name, events, goal, frames=60)
    deadline = Timer(45, proc.kill)
    deadline.start()
    conn = PublicConnection.from_process(proc)
    failures: list[str] = []
    stages: dict[str, Any] = {}
    try:
        wait_until_ready(conn, timeout_s=15.0)
        first_turn = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
        stages["first_decision"] = first_turn["decision"]
        if not first_turn["proposal"]:
            failures.append(f"first turn did not propose: {first_turn['decision']}")
        else:
            first_outcome = wait_for_outcome(conn, first_turn["proposal"], timeout_s=15.0)
            stages["first_outcome"] = first_outcome["status"]
            if first_outcome["status"] != "rejected":
                failures.append(f"expected rejected first outcome, got {first_outcome}")

            second_turn = execute_turn(conn, backend=backend, llm_cmd=llm_cmd)
            stages["second_decision"] = second_turn["decision"]
            if not second_turn["proposal"]:
                failures.append("second turn did not propose after rejection")
            else:
                applied = wait_for_outcome(conn, second_turn["proposal"], timeout_s=15.0)
                stages["applied_status"] = applied["status"]
                stages["applied_diagnosis"] = applied.get("diagnosis")
                if applied["status"] != "loaded":
                    failures.append(f"expected loaded after approve, got {applied}")
                elif applied["diagnosis"].get("kind") != "visible":
                    failures.append(f"post-reload diagnosis not visible: {applied['diagnosis']}")

                # Wait for user navigation (docs/notes.txt selected) before requesting undo.
                nav_deadline = time.monotonic() + 15.0
                while time.monotonic() < nav_deadline:
                    picked = conn.call({"method": "picked"})
                    if (picked.get("item") or {}).get("id", "").endswith("docs/notes.txt"):
                        break
                    time.sleep(0.03)
                else:
                    failures.append("never observed docs/notes.txt selection before undo")

                if not failures:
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
                        undone = wait_for_outcome(conn, undo_turn["proposal"], timeout_s=15.0)
                        stages["undone_status"] = undone["status"]
                        stages["undone_diagnosis"] = undone.get("diagnosis")
                        if undone["status"] != "loaded":
                            failures.append(f"expected loaded after undo, got {undone}")
                        elif undone["diagnosis"].get("kind") != "hidden":
                            failures.append(
                                f"post-undo diagnosis not hidden: {undone['diagnosis']}"
                            )
                        final_pick = conn.call({"method": "picked"})
                        final_id = (final_pick.get("item") or {}).get("id", "")
                        stages["final_selected"] = final_id
                        if not final_id.endswith("docs/notes.txt"):
                            failures.append(f"undo lost docs/notes.txt selection: {final_id}")
        assert proc.stdin is not None
        proc.stdin.close()
        rc = proc.wait(timeout=15)
        stderr = proc.stderr.read() if proc.stderr else ""
        if rc != 0:
            failures.append(f"rune exited with {rc}: {stderr.strip()}")
    except ProtocolError as err:
        failures.append(f"protocol error: {err}")
    finally:
        deadline.cancel()
        if proc.poll() is None:
            proc.kill()

    transcript_path = out_dir / f"rune-{case_name}.jsonl"
    _write_transcript(transcript_path, conn.transcript)
    return {
        "case": case_name,
        "renderer": "rune",
        "backend": backend,
        "goal": goal,
        "passed": not failures,
        "failures": failures,
        "stages": stages,
        "proposals": len(conn.proposal_calls()),
        "elapsed_ms": round((time.monotonic() - t0) * 1000.0, 2),
        "transcript": str(transcript_path),
        "snapshot": str(snap_path),
    }


def run_live_session(
    binary: Path | None,
    out_dir: Path,
    *,
    app: str,
    goal: str,
    backend: str,
    llm_cmd: str | None,
    socket_path: Path | None = None,
) -> int:
    """Launch a real interactive GPUI or Rune window (or attach to --agent-socket) and steer it."""
    out_dir.mkdir(parents=True, exist_ok=True)
    forbidden = RELAY_FORBIDDEN_WIRE_TOKENS if app == "relay" else None
    if socket_path is not None:
        kwargs = {"forbidden_tokens": forbidden} if forbidden else {}
        conn = PublicConnection.from_unix_socket(socket_path, **kwargs)
        try:
            interactive_loop(conn, backend=backend, llm_cmd=llm_cmd)
        finally:
            conn.close()
            transcript_path = out_dir / f"live-socket-{int(time.time())}.jsonl"
            _write_transcript(transcript_path, conn.transcript)
            print(f"Saved transcript ({len(conn.transcript)} exchanges) to {transcript_path}")
        return 0

    if binary is None:
        raise ValueError("--binary is required when --socket is not provided")
    env = dict(os.environ)
    if app == "relay":
        if goal:
            env["MOONFRAME_AGENT_GOAL"] = goal
        cmd = [str(binary), "--profile", "relay", "--agent"]
    else:
        env["MOONFRAME_EXPLORER_AGENT"] = "1"
        if goal:
            env["MOONFRAME_EXPLORER_GOAL"] = goal
        env.pop("MOONFRAME_EXPLORER_STDIO", None)
        cmd = [str(binary), "--no-user"]

    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
        env=env,
    )
    kwargs = {"forbidden_tokens": forbidden} if forbidden else {}
    conn = PublicConnection.from_process(proc, **kwargs)
    try:
        interactive_loop(conn, backend=backend, llm_cmd=llm_cmd)
    finally:
        if proc.stdin and not proc.stdin.closed:
            proc.stdin.close()
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
        transcript_path = out_dir / f"live-{int(time.time())}.jsonl"
        _write_transcript(transcript_path, conn.transcript)
        print(f"Saved transcript ({len(conn.transcript)} exchanges) to {transcript_path}")
    return 0


def resolve_out_dir(out_arg: Path | None) -> Path:
    """Return a safe output directory, creating a private temp dir when omitted."""
    if out_arg is None:
        return Path(tempfile.mkdtemp(prefix="mf-agent-trial-")).resolve()
    if out_arg.is_symlink():
        raise ValueError(f"Refusing to use symlinked output directory: {out_arg}")
    out_dir = out_arg.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    return out_dir


def write_report(out_dir: Path, summary: dict[str, Any]) -> Path:
    """Write summary.json without following an existing symlink."""
    report_path = out_dir / "summary.json"
    if report_path.is_symlink():
        raise ValueError(f"Refusing to overwrite symlinked report path: {report_path}")
    flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC
    if hasattr(os, "O_NOFOLLOW"):
        flags |= os.O_NOFOLLOW
    fd = os.open(report_path, flags, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as handle:
        handle.write(json.dumps(summary, indent=2) + "\n")
    return report_path


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--mode",
        choices=["suite", "live"],
        default="suite",
        help="Run automated suite on Rune or launch a live interactive window (GPUI/Rune).",
    )
    parser.add_argument(
        "--renderer",
        choices=["rune", "gpui"],
        default="rune",
        help="Target renderer for --mode suite (rune uses --snap/--script; gpui uses MOONFRAME_EXPLORER_DRIVER).",
    )
    parser.add_argument(
        "--app",
        choices=["explorer", "relay"],
        default="explorer",
        help="Target application: explorer (live_explorer) or relay (unified --agent on examples/relay).",
    )
    parser.add_argument(
        "--transport",
        choices=["stdio", "socket"],
        default="stdio",
        help="Unified --agent transport for --app relay: stdio (--agent) or socket (--agent-socket).",
    )
    parser.add_argument(
        "--socket",
        type=Path,
        default=None,
        help="Connect --mode live directly to a running window's --agent-socket <path>.",
    )
    parser.add_argument(
        "--binary",
        type=Path,
        default=None,
        help="Path to built binary (moonframe for --app relay, or live_explorer for --app explorer).",
    )
    parser.add_argument(
        "--backend",
        choices=["heuristic", "llm"],
        default="heuristic",
        help="Decision backend for automated turns or interactive 'auto' command.",
    )
    parser.add_argument(
        "--llm-cmd",
        default=None,
        help="Optional command receiving JSON prompt on stdin and printing JSON decision on stdout.",
    )
    parser.add_argument(
        "--goal",
        default="Why did my file sizes disappear? Keep them visible without widening this pane.",
        help="Initial goal text for --mode live.",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help="Directory for JSONL transcripts, snapshots, and summary report (default: private mkdtemp).",
    )
    args = parser.parse_args(argv)
    out_dir = resolve_out_dir(args.out)

    if args.mode == "live":
        return run_live_session(
            args.binary.resolve() if args.binary else None,
            out_dir,
            app=args.app,
            goal=args.goal,
            backend=args.backend,
            llm_cmd=args.llm_cmd,
            socket_path=args.socket.resolve() if args.socket else None,
        )

    if args.binary is None:
        parser.error("--binary is required for --mode suite")

    if args.app == "relay":
        results = run_suite_relay(
            args.binary.resolve(),
            out_dir,
            renderer=args.renderer,
            transport=args.transport,
            backend=args.backend,
            llm_cmd=args.llm_cmd,
        )
    elif args.renderer == "gpui" or args.backend == "llm":
        results = run_suite_driver(
            args.binary.resolve(),
            out_dir,
            renderer=args.renderer,
            backend=args.backend,
            llm_cmd=args.llm_cmd,
        )
    else:
        results = run_suite_rune(
            args.binary.resolve(),
            out_dir,
            backend=args.backend,
            llm_cmd=args.llm_cmd,
        )
    summary = {
        "out": str(out_dir),
        "total": len(results),
        "passed": sum(1 for r in results if r["passed"]),
        "failed": sum(1 for r in results if not r["passed"]),
        "results": results,
    }
    write_report(out_dir, summary)
    print(json.dumps(summary, indent=2))
    return 0 if summary["failed"] == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
