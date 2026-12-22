"""Human-controlled, open-ended trial over the unified public agent protocol.

The terminal and the review connection belong to the trusted operator.
The external peer receives only a question, a pick and public protocol replies.
No model SDK, command execution, intent classifier or scripted approvals.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import socket
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable

from protocol import (
    ProtocolError,
    assert_advertised,
    check_wire_privacy,
    diagnose_layout,
    inspect_pick,
    propose_choice,
    propose_undo,
    wait_for_outcome,
)
from trial_host import Host, Work, external_peer, native_host

MAX_LINE = 32768
MAX_CALLS = 48
MAX_TURNS = 64


def require(condition: bool, code: str) -> None:
    if not condition:
        raise ProtocolError(code)


def unique_object(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate_key")
        result[key] = value
    return result


class Peer:
    def __init__(self, connection: socket.socket):
        self.connection = connection
        self.reader = connection.makefile("rb")

    def close(self) -> None:
        self.reader.close()

    def receive(self) -> dict[str, str]:
        raw = self.reader.readline(MAX_LINE + 1)
        require(bool(raw), "disconnected")
        require(len(raw) <= MAX_LINE and raw.endswith(b"\n"), "line_limit")
        value = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
        require(isinstance(value, dict) and 1 <= len(value) <= 6, "invalid_request")
        for key, field in value.items():
            require(isinstance(field, str), "invalid_request")
            limit = 4096 if key in ("answer", "id") else 1024
            require(len(field.encode("utf-8")) <= limit, "field_limit")
        return value

    def send(self, value: dict[str, Any]) -> None:
        raw = json.dumps(value, separators=(",", ":"), allow_nan=False).encode()
        require(len(raw) <= 256 * 1024, "reply_limit")
        self.connection.sendall(raw + b"\n")


def public_description(inspection: dict[str, Any]) -> dict[str, Any]:
    description = dict(inspection["description"])
    # The unified host can supply an example request. Never prime the peer
    # with that example or advertise operations outside this bridge.
    if "edit_site" in description:
        site = dict(description["edit_site"])
        site.pop("request", None)
        description["edit_site"] = site
    methods = {
        # keep-sorted start
        "actions",
        "describe",
        "explain",
        "outcome",
        "picked",
        "propose_site",
        "propose_site_undo",
        "query",
        "status",
        # keep-sorted end
    }
    description["requests"] = [
        shape for shape in description["requests"] if shape["method"] in methods
    ]
    return description


def target_of(inspection: dict[str, Any]) -> dict[str, str]:
    if inspection["scope"] == "picked_layout":
        return {}
    picked = inspection["picked"]
    return {
        "owner": picked["owner"],
        "action": picked["item"]["action"],
        "id": picked["item"]["id"],
    }


def checked_inspection(host: Host) -> dict[str, Any]:
    inspection = inspect_pick(host.conn)
    picked = inspection["picked"]
    if host.app == "starter":
        require(inspection["scope"] == "picked_owner", "wrong_scope")
        require(
            picked.get("owner") == "explorer#files"
            and picked.get("permission") == "read"
            and picked["item"].get("action") == "explorer.select"
            and picked["item"].get("selected") is True
            and picked["item"]["id"].startswith("/sample/"),
            "select_sample_file",
        )
    else:
        require(inspection["scope"] == "picked_layout", "wrong_scope")
        require(inspection["description"].get("action_permission") == "none", "scope")
    explanation = inspection["explanation"]
    require(explanation.get("version") == 2, "missing_causal_explanation")
    require(
        explanation.get("revision", inspection["revision"]) == inspection["revision"],
        "stale_explanation",
    )
    cause = explanation.get("observed", {}).get("cause")
    require(isinstance(cause, dict), "missing_cause")
    require(
        cause.get("revision", inspection["revision"]) == inspection["revision"],
        "stale_cause",
    )
    require(cause.get("current", True) is True, "stale_cause")
    require(
        type(inspection["status"].get("proposal_count")) is int,
        "missing_proposal_count",
    )
    return inspection


def layout(inspection: dict[str, Any]) -> dict[str, Any]:
    info = inspection["diagnosis"]
    require(info["kind"] in ("visible", "hidden"), "unknown_layout")
    require(
        all(
            math.isfinite(info[key]) and info[key] >= 0 for key in ("minimum", "width")
        ),
        "invalid_layout",
    )
    require(
        (info["kind"] == "visible") == (info["width"] >= info["minimum"]),
        "inconsistent_layout",
    )
    return info


def verify_same(before: dict[str, Any], after: dict[str, Any], count: int) -> None:
    require(
        before["revision"] == after["revision"]
        and before["scope"] == after["scope"]
        and before["picked"] == after["picked"]
        and before["diagnosis"] == after["diagnosis"]
        and before["offer"] == after["offer"],
        "stale_pick",
    )
    require(after["status"]["proposal_count"] == count, "unexpected_proposal")


def reviewed_transition(
    summary: dict[str, Any], before: dict[str, Any], undo: bool
) -> tuple[int, int]:
    # ReviewSummary::to_data currently exposes from/to only in the shared
    # host-authored message. Refuse unfamiliar copy instead of guessing.
    require(summary.get("undo") is undo, "wrong_review_mode")
    require(bool(summary.get("items")), "empty_preview")
    match = re.fullmatch(
        r"Minimum width for .+ changes from ([0-9]+) to ([0-9]+) pt\.",
        summary.get("message", ""),
    )
    require(match is not None, "unknown_review")
    old, new = map(int, match.groups())
    require(old == layout(before)["minimum"] and old != new, "wrong_review")
    offer = before["description"]["edit_site"]
    require(offer["site"] == layout(before)["feature"], "wrong_site")
    if "next" in offer:
        require(offer["next"] == new, "wrong_review")
    return old, new


def numeric_edit(before: bytes, after: bytes, old: int, new: int) -> bool:
    # The two existing host adapters authorize a single numeric declaration.
    pattern = rb"(?m)^local [a-zA-Z_][a-zA-Z_0-9]* = (" + str(old).encode() + rb")\r?$"
    return any(
        before[: match.start(1)] + str(new).encode() + before[match.end(1) :] == after
        for match in re.finditer(pattern, before)
    )


@dataclass(frozen=True)
class Applied:
    original: bytes
    changed: bytes
    old: int
    new: int
    feature: str
    revision: str
    work: Work


def evidence_layout(inspection: dict[str, Any]) -> dict[str, Any]:
    # No passthrough fields from a question, peer, host, filesystem or review.
    info = inspection["diagnosis"]
    result = {"kind": info["kind"]}
    if info["kind"] in ("visible", "hidden"):
        layout(inspection)
        result.update(width=info["width"], minimum=info["minimum"])
    result["offer"] = inspection["offer"] is not None
    result["allocated"] = inspection["causal"]["allocated_bounds"] is not None
    return result


class Trial:
    def __init__(
        self,
        host: Host,
        decide: Callable[[dict[str, Any]], str],
    ):
        self.host = host
        self.decide = decide
        self.applied: Applied | None = None
        self.last_token = 0
        self.turn_number = 0

    def review_proposal(
        self,
        request: dict[str, str],
        before: dict[str, Any],
        work: Work,
        source: bytes,
        record: dict[str, Any],
    ) -> tuple[dict[str, Any], dict[str, Any], dict[str, Any]]:
        conn = self.host.conn
        review = self.host.review
        offer = before["offer"]
        require(offer is not None, "no_offer")
        undo = request["method"] == "propose_site_undo"
        require(offer["mode"] == ("undo" if undo else "apply"), "wrong_mode")
        require(offer["method"] == request["method"], "wrong_method")
        expected = {
            "method": request["method"],
            **target_of(before),
            "revision": before["revision"],
        }
        if not undo and before["scope"] == "picked_owner":
            expected["change"] = request.get("change", "")
        require(request == expected, "wrong_target")
        count = before["status"]["proposal_count"]
        verify_same(before, checked_inspection(self.host), count)
        require(self.host.source.read_bytes() == source, "source_drift")
        require(self.host.work(before) == work, "work_drift")
        if undo:
            require(self.applied is not None, "missing_baseline")
            require(source == self.applied.changed, "source_drift")
            proposal = propose_undo(conn, before)
        else:
            require(self.applied is None, "unexpected_apply")
            if before["scope"] == "picked_layout":
                # This shape has no change parameter. Only the host may
                # select an unambiguous grant for a private layout.
                require(len(offer["choices"]) == 1, "ambiguous_offer")
                key = offer["choices"][0]["key"]
            else:
                key = request["change"]
            proposal = propose_choice(conn, before, key)
        record["proposals"] = 1
        pending = review.send({"review": "summary"})
        token = pending.get("token")
        require(
            pending.get("ok") is True
            and pending.get("pending") is True
            and type(token) is int
            and token > self.last_token,
            "invalid_review",
        )
        self.last_token = token
        summary = pending["summary"]
        check_wire_privacy(summary)
        old, new = reviewed_transition(summary, before, undo)
        if undo:
            require(
                (old, new) == (self.applied.new, self.applied.old)
                and layout(before)["feature"] == self.applied.feature,
                "wrong_inverse",
            )
        shell = review.send({"review": "check_confirm_shell"})
        require(
            shell.get("ok") is True
            and shell.get("rendered") is True
            and shell.get("message") == summary["message"],
            "unverified_preview",
        )
        decision = self.decide(summary)
        require(decision in ("reject", "conflict", "approve"), "invalid_decision")
        record["review"] = decision
        # No peer calls run while the human is deciding. Recheck the
        # displayed summary and pass its exact token back on approval.
        require(review.send({"review": "summary"}) == pending, "replaced_review")
        require(self.host.source.read_bytes() == source, "source_drift")
        require(self.host.work(before) == work, "work_drift")
        if decision == "reject":
            reply = review.send({"review": "reject", "token": token})
            require(
                reply.get("ok") is True and reply.get("state") == "denied", "reject"
            )
            expected_state = "denied"
        else:
            reply = review.send(
                {
                    "review": "approve",
                    "token": token,
                    "simulate_conflict": decision == "conflict",
                }
            )
            if decision == "conflict":
                require(
                    reply.get("ok") is False and reply.get("error") == "conflict",
                    "conflict",
                )
                expected_state = "conflict"
            else:
                require(
                    reply.get("ok") is True and reply.get("state") == "written",
                    "approval",
                )
                expected_state = "loaded"

        checked = wait_for_outcome(conn, proposal, timeout_s=20)
        receipt = checked["outcome"]
        require(
            receipt.get("proposal") == proposal["proposal"]
            and receipt.get("revision") == before["revision"]
            and receipt.get("state") == expected_state
            and receipt.get("written") is (expected_state == "loaded"),
            "receipt_mismatch",
        )
        after = checked_inspection(self.host)
        disk = self.host.source.read_bytes()
        require(after["status"]["proposal_count"] == count + 1, "proposal_count")
        require(self.host.work(after) == work, "work_lost")
        record["outcome"] = expected_state
        if expected_state != "loaded":
            require(receipt.get("loaded_revision") is None, "unexpected_reload")
            require(disk == source, "unexpected_write")
            verify_same(before, after, count + 1)
        else:
            require(checked["status"] == "loaded", "missing_reload")
            require(
                after["revision"] == receipt["loaded_revision"]
                and after["revision"] != before["revision"]
                and after["scope"] == before["scope"]
                and target_of(after) == target_of(before)
                and checked["live"] == after["picked"]
                and checked["diagnosis"] == after["diagnosis"],
                "reload_mismatch",
            )
            previous, current = layout(before), layout(after)
            require(
                previous["feature"] == current["feature"]
                and previous["width"] == current["width"]
                and current["minimum"] == new
                and previous["kind"] != current["kind"],
                "wrong_effect",
            )
            require(numeric_edit(source, disk, old, new), "unexpected_diff")
            record["draw_observed"] = receipt["draw"] == "observed"
            if undo:
                require(disk == self.applied.original, "restore_mismatch")
                record["continued_work"] = before[
                    "revision"
                ] != self.applied.revision and work.continued_from(
                    self.applied.work, self.host.app
                )
                record["outcome"] = (
                    "selective_undo" if record["continued_work"] else "undo"
                )
                self.applied = None
            else:
                self.applied = Applied(
                    source, disk, old, new, current["feature"], after["revision"], work
                )
                record["outcome"] = "apply"
        record["bytes_verified"] = True
        record["work_preserved"] = True
        ack = {
            "proposed": True,
            "proposal": proposal["proposal"],
            "revision": proposal["revision"],
        }
        return ack, receipt, after

    def turn(
        self,
        question: str,
        peer: Any,
        record: dict[str, Any],
        control: str = "open",
    ) -> str:
        """Run one free request. Control is a private scoring constraint."""
        require(control in ("open", "explain", "unchanged"), "invalid_control")
        require(bool(question.strip()) and len(question.encode()) <= 4096, "question")
        self.turn_number += 1
        require(self.turn_number <= MAX_TURNS, "turn_limit")
        record.update(
            turn=self.turn_number,
            control=control,
            attempted=0,
            proposals=0,
            verified=False,
            calls=[],
        )
        before = checked_inspection(self.host)
        source = self.host.source.read_bytes()
        work = self.host.work(before)
        record["before"] = evidence_layout(before)
        peer.send(
            {"turn": self.turn_number, "question": question, "picked": before["picked"]}
        )
        current = before
        described = explained = observed = queried = False
        receipt = None
        for _ in range(MAX_CALLS):
            request = peer.receive()
            if set(request) == {"answer"}:
                answer = request["answer"]
                require(
                    isinstance(answer, str) and bool(answer.strip()), "empty_answer"
                )
                require(described and explained, "missing_inspection")
                if receipt is not None:
                    require(observed, "unread_receipt")
                    if receipt["state"] == "loaded":
                        require(queried, "missing_query")
                final = checked_inspection(self.host)
                verify_same(current, final, current["status"]["proposal_count"])
                require(self.host.work(final) == work, "work_lost")
                if receipt is None:
                    require(self.host.source.read_bytes() == source, "unexpected_write")
                    record.update(
                        outcome="unchanged", bytes_verified=True, work_preserved=True
                    )
                else:
                    expected = self.applied.changed if self.applied else source
                    if record["outcome"] in ("undo", "selective_undo"):
                        # The exact restoration was verified against the retained
                        # baseline before releasing the inverse.
                        expected = restored
                    require(self.host.source.read_bytes() == expected, "source_drift")
                record["after"] = evidence_layout(final)
                record["verified"] = True
                return answer

            method = request.get("method")
            if method in ("propose_site", "propose_site_undo"):
                record["attempted"] += 1
                require(control == "open", "unnecessary_proposal")
            require(
                method
                in (
                    "describe",
                    "status",
                    "picked",
                    "query",
                    "actions",
                    "explain",
                    "propose_site",
                    "propose_site_undo",
                    "outcome",
                ),
                "unauthorized",
            )
            record["calls"].append(method)
            description = public_description(current)
            assert_advertised(description, request)
            if method == "describe":
                described = True
                response = description
            elif method == "status":
                response = {
                    key: current["status"][key]
                    for key in ("state", "revision", "current", "proposal_count")
                }
            elif method == "picked":
                response = current["picked"]
            elif method == "actions":
                require(current["scope"] == "picked_owner", "unauthorized")
                response = self.host.conn.call(request)
                require(
                    response.get("revision") == current["revision"]
                    and response.get("owner") == current["picked"]["owner"],
                    "stale_actions",
                )
            elif method in ("query", "explain"):
                expected = {"method": method, **target_of(current)}
                if method == "explain":
                    expected["revision"] = current["revision"]
                require(request == expected, "wrong_target")
                response = self.host.conn.call(request)
                if method == "query":
                    require(response == current["picked"], "stale_query")
                    queried = True
                else:
                    require(
                        diagnose_layout(response) == current["diagnosis"]
                        and response.get("revision", current["revision"])
                        == current["revision"],
                        "stale_explanation",
                    )
                    if receipt is not None and receipt["state"] == "loaded":
                        require(observed and queried, "verify_receipt_first")
                    explained = True
            elif method == "outcome":
                require(receipt is not None, "no_proposal")
                require(
                    request["proposal"] == receipt["proposal"]
                    and request["revision"] == receipt["revision"],
                    "wrong_receipt",
                )
                response = self.host.conn.call(request)
                require(response == receipt, "receipt_changed")
                observed = True
            else:
                require(receipt is None and described and explained, "inspect_first")
                if method == "propose_site_undo":
                    require(self.applied is not None, "missing_baseline")
                    restored = self.applied.original
                response, receipt, current = self.review_proposal(
                    request, before, work, source, record
                )
                if receipt["state"] == "loaded":
                    explained = queried = False
            peer.send(response)
        raise ProtocolError("call_limit")


def human_review(summary: dict[str, Any]) -> str:
    print("\nTrusted host preview")
    print(json.dumps(summary, indent=2, ensure_ascii=True))
    choice = input("Type approve, reject, or conflict (simulated disk conflict): ")
    return choice if choice in ("approve", "conflict") else "reject"


def run(args: argparse.Namespace) -> int:
    require(sys.stdin.isatty() and sys.stdout.isatty(), "terminal_required")
    width = (
        args.width
        if args.width is not None
        else (239 if args.app == "starter" else 260)
    )
    require(160 <= width <= 480, "width")
    if args.app == "relay":
        require(240 <= width <= 380, "width")
    # Refuse to append to fixture data or overwrite a previous trial.
    fd = os.open(args.out, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as log:
        with native_host(args.binary, args.app, width) as host, external_peer() as sock:
            peer = Peer(sock)
            trial = Trial(host, human_review)
            try:
                while trial.turn_number < MAX_TURNS:
                    print("\nChoose the live target and finish any work before asking.")
                    question = input("Free request (empty ends session): ")
                    if not question.strip():
                        break
                    control = (
                        input(
                            "Private audit constraint [open / explain / unchanged]: "
                        ).strip()
                        or "open"
                    )
                    require(
                        control in ("open", "explain", "unchanged"), "invalid_control"
                    )
                    record = {
                        "schema": 1,
                        "origin": "live-unattested",
                        "app": args.app,
                        "renderer": args.renderer,
                        "verified": False,
                    }
                    start = time.monotonic()
                    try:
                        answer = trial.turn(question, peer, record, control)
                        # Escape terminal controls, including ANSI and bidi.
                        print("External answer:", json.dumps(answer, ensure_ascii=True))
                        print("Verified protocol outcome:", record["outcome"])
                        grade = input(
                            "Operator assessment [met / missed / uncertain]: "
                        )
                        record["operator"] = (
                            grade if grade in ("met", "missed") else "uncertain"
                        )
                        peer.send({"turn_complete": trial.turn_number})
                    except ProtocolError as error:
                        record["verified"] = False
                        record["failure"] = (
                            error.code
                            if error.code
                            in (
                                "unnecessary_proposal",
                                "wrong_target",
                                "wrong_receipt",
                                "stale_pick",
                                "unread_receipt",
                                "missing_inspection",
                                "work_lost",
                                "receipt_mismatch",
                                "wrong_effect",
                                "unexpected_diff",
                                "restore_mismatch",
                                "replaced_review",
                                "select_sample_file",
                                "missing_work",
                                "unauthorized",
                            )
                            else "protocol_failure"
                        )
                        raise
                    except BaseException:
                        record.update(verified=False, failure="interrupted")
                        raise
                    finally:
                        record["elapsed_ms"] = round((time.monotonic() - start) * 1000)
                        log.write(
                            json.dumps(record, sort_keys=True, allow_nan=False) + "\n"
                        )
                        log.flush()
                        host.conn.transcript.clear()
            finally:
                peer.close()
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--app", choices=("starter", "relay"), required=True)
    parser.add_argument("--renderer", choices=("gpui", "rune"), required=True)
    parser.add_argument("--width", type=int)
    parser.add_argument("--out", type=Path, required=True)
    try:
        return run(parser.parse_args())
    except (Exception, KeyboardInterrupt):
        # Exceptions from a host or peer can contain private reply fragments.
        print(
            "Trial stopped. No unverified outcome counts as success.", file=sys.stderr
        )
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
