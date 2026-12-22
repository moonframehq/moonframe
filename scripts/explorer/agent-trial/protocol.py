"""Public WindowAgent v1 NDJSON protocol client for unfamiliar-agent trials.

Speaks strictly the advertised public protocol (`describe`, `status`, `picked`,
`query`, `explain`, `propose_site`, `propose_site_undo`, `outcome`, and
read-only `publish_explanation`). Enforces wire redaction on every reply and
records a complete timestamped transcript.
"""

from __future__ import annotations

import json
import socket
import time
from pathlib import Path
from typing import Any, Callable

FORBIDDEN_WIRE_TOKENS = (
    ".luau",
    "SIZE_MIN_WIDTH",
    "TIME_BELOW_MINIMUM",
    "ui.text",
    "12 KB",
    "728 B",
    "8.3 KB",
)

RELAY_FORBIDDEN_WIRE_TOKENS = FORBIDDEN_WIRE_TOKENS + (
    "conversation-list",
    "sidebar#",
    "select_chat",
    '"owner"',
    '"id"',
    '"action"',
    '"source"',
    '"path"',
    "Ana Souza",
    "Kenji Mori",
    "Léa Martin",
    "@ana.souza",
    "4819#",
    "Train tickets",
    "37291 04412",
    "Bea",
    "Example",
    "9:41",
    "9:42",
)


class ProtocolError(RuntimeError):
    """Raised when the host returns an error or violates the v1 protocol."""

    def __init__(self, code: str, message: str = "") -> None:
        super().__init__(message or code)
        self.code = code


class WirePrivacyError(ProtocolError):
    """Raised if private source, constant names, or labels leak on the wire."""


def check_wire_privacy(
    reply: Any,
    forbidden: tuple[str, ...] = FORBIDDEN_WIRE_TOKENS,
) -> None:
    serialized = json.dumps(reply, sort_keys=True)
    for token in forbidden:
        if token in serialized:
            raise WirePrivacyError("privacy_leak", f"Wire leaked forbidden token {token!r}")


def _request_shape(request: dict[str, Any]) -> dict[str, Any]:
    return {
        k: (v if k == "method" else "string")
        for k, v in request.items()
    }


def assert_advertised(description: dict[str, Any], request: dict[str, Any]) -> None:
    requests = description.get("requests")
    if not isinstance(requests, list):
        raise ProtocolError("invalid", "describe missing requests list")
    method = request.get("method")
    matches = [entry for entry in requests if entry.get("method") == method]
    if not matches:
        raise ProtocolError("refused", f"{method} is not advertised")
    if len(matches) > 1:
        raise ProtocolError("ambiguous", f"multiple shapes advertised for {method}")
    if matches[0] != _request_shape(request):
        raise ProtocolError("invalid", f"request shape mismatch for {method}")


class PublicConnection:
    """Thin NDJSON transport with transcript recording and privacy checking."""

    def __init__(
        self,
        send_fn: Callable[[dict[str, Any]], dict[str, Any]],
        *,
        forbidden_tokens: tuple[str, ...] = FORBIDDEN_WIRE_TOKENS,
        close_fn: Callable[[], None] | None = None,
    ) -> None:
        self._send = send_fn
        self._forbidden = forbidden_tokens
        self._close = close_fn
        self.transcript: list[dict[str, Any]] = []
        self._seq = 0

    @classmethod
    def from_process(
        cls,
        proc: Any,
        *,
        forbidden_tokens: tuple[str, ...] = FORBIDDEN_WIRE_TOKENS,
    ) -> "PublicConnection":
        def exchange(req: dict[str, Any]) -> dict[str, Any]:
            line = json.dumps(req, separators=(",", ":"))
            proc.stdin.write(line + "\n")
            proc.stdin.flush()
            raw = proc.stdout.readline()
            if not raw:
                raise ProtocolError("disconnected", f"EOF while awaiting {req.get('method')}")
            return json.loads(raw)

        return cls(exchange, forbidden_tokens=forbidden_tokens)

    @classmethod
    def from_unix_socket(
        cls,
        sock_path: Path | str,
        *,
        timeout_s: float = 15.0,
        forbidden_tokens: tuple[str, ...] = FORBIDDEN_WIRE_TOKENS,
    ) -> "PublicConnection":
        sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        sock.settimeout(timeout_s)
        sock.connect(str(sock_path))
        reader = sock.makefile("r", encoding="utf-8")

        def exchange(req: dict[str, Any]) -> dict[str, Any]:
            line = json.dumps(req, separators=(",", ":")) + "\n"
            sock.sendall(line.encode("utf-8"))
            raw = reader.readline()
            if not raw:
                raise ProtocolError("disconnected", f"EOF while awaiting {req.get('method')}")
            return json.loads(raw)

        def close() -> None:
            for obj in (reader, sock):
                try:
                    obj.close()
                except OSError:
                    pass

        return cls(exchange, forbidden_tokens=forbidden_tokens, close_fn=close)

    def close(self) -> None:
        if self._close is not None:
            self._close()

    def call(self, request: dict[str, Any]) -> dict[str, Any]:
        self._seq += 1
        t0 = time.monotonic()
        reply = self._send(request)
        elapsed_ms = round((time.monotonic() - t0) * 1000.0, 3)
        check_wire_privacy(reply, self._forbidden)
        self.transcript.append({
            "seq": self._seq,
            "elapsed_ms": elapsed_ms,
            "request": request,
            "response": reply,
        })
        if isinstance(reply, dict) and "error" in reply:
            code = reply["error"].get("code", "unknown")
            raise ProtocolError(code, f"Host error on {request.get('method')}: {code}")
        return reply

    def proposal_calls(self) -> list[dict[str, Any]]:
        return [
            entry
            for entry in self.transcript
            if entry["request"].get("method") in ("propose_site", "propose_site_undo")
        ]


def diagnose_layout(explanation: dict[str, Any]) -> dict[str, Any]:
    """Mirror window_agent::client::LayoutDiagnosis from v1 or v2 explain output."""
    if explanation.get("version") not in (1, 2) or not isinstance(explanation.get("declared"), dict):
        return {"kind": "unknown"}
    declared = explanation["declared"]
    if "layout" not in declared or declared["layout"] is None:
        return {"kind": "missing_value"}
    layout = declared["layout"]
    if not isinstance(layout, dict):
        return {"kind": "unknown"}
    feature = layout.get("feature")
    width = layout.get("width")
    minimum = layout.get("minimum")
    shown = layout.get("shown")
    if (
        not isinstance(feature, str)
        or not feature.strip()
        or not isinstance(width, (int, float))
        or isinstance(width, bool)
        or not isinstance(minimum, (int, float))
        or isinstance(minimum, bool)
        or not isinstance(shown, bool)
    ):
        return {"kind": "unknown"}
    return {
        "kind": "visible" if shown else "hidden",
        "feature": feature,
        "width": float(width),
        "minimum": float(minimum),
        "input": layout.get("input"),
        "comparison": layout.get("comparison"),
    }


def _parse_rect(raw: Any) -> dict[str, float] | None:
    if not isinstance(raw, dict):
        return None
    out: dict[str, float] = {}
    for key in ("x", "y", "width", "height"):
        val = raw.get(key)
        if not isinstance(val, (int, float)) or isinstance(val, bool):
            return None
        out[key] = float(val)
    return out


def extract_causal(explanation: dict[str, Any]) -> dict[str, Any]:
    """Extract Track 3 v2 causal fields when present; stay 100% v1-compatible."""
    version = explanation.get("version")
    observed = explanation.get("observed")
    if not isinstance(observed, dict):
        observed = {}

    allocated_bounds = None
    raw_bounds = observed.get("allocated_bounds")
    if isinstance(raw_bounds, dict):
        bounds = _parse_rect(raw_bounds.get("bounds"))
        visible = _parse_rect(raw_bounds.get("visible"))
        if bounds is not None and visible is not None:
            allocated_bounds = {
                "renderer": raw_bounds.get("renderer"),
                "bounds": bounds,
                "visible": visible,
                "clipped": bool(raw_bounds.get("clipped", False)),
                "clipped_edges": [
                    e for e in (raw_bounds.get("clipped_edges") or []) if isinstance(e, str)
                ],
                "visible_fraction": raw_bounds.get("visible_fraction"),
                "occluded": bool(raw_bounds.get("occluded", False)),
                "occluded_by": raw_bounds.get("occluded_by"),
                "label_clipped": raw_bounds.get("label_clipped"),
                "opacity": raw_bounds.get("opacity"),
                "exiting": raw_bounds.get("exiting"),
                "focused": raw_bounds.get("focused"),
            }

    winning_style = None
    raw_style = observed.get("winning_style")
    if isinstance(raw_style, dict):
        winners: list[dict[str, Any]] = []
        raw_winners = raw_style.get("winners")
        if isinstance(raw_winners, dict):
            for prop_key, entry in sorted(raw_winners.items()):
                if not isinstance(entry, dict):
                    continue
                tier = entry.get("tier")
                selector = entry.get("selector")
                val = entry.get("value")
                if isinstance(tier, str) and isinstance(selector, str) and isinstance(val, str):
                    winners.append({
                        "property": entry.get("property") or prop_key,
                        "tier": tier,
                        "selector": selector,
                        "value": val,
                        "inherited": bool(entry.get("inherited", False)),
                    })
        states = raw_style.get("states") if isinstance(raw_style.get("states"), dict) else {}
        hover_rules = raw_style.get("hover_rules")
        winning_style = {
            "part": raw_style.get("part"),
            "classes": [c for c in (raw_style.get("classes") or []) if isinstance(c, str)],
            "classes_omitted": bool(raw_style.get("classes_omitted", False)),
            "states": {
                "selected": states.get("selected"),
                "focus": states.get("focus"),
                "disabled": states.get("disabled"),
            },
            "named_state": raw_style.get("named_state"),
            "winners": winners,
            "has_hover_rules": isinstance(hover_rules, list) and len(hover_rules) > 0,
        }

    cause = None
    raw_cause = observed.get("cause")
    if isinstance(raw_cause, dict):
        ancestry = []
        for step in raw_cause.get("ancestry") or []:
            if isinstance(step, dict) and isinstance(step.get("kind"), str):
                ancestry.append({
                    "kind": step["kind"],
                    "cause_kind": step.get("cause_kind"),
                    "cause": step.get("cause"),
                    "succeeded": bool(step.get("succeeded", True)),
                })
        provider_inputs = [
            item["key"]
            for item in (raw_cause.get("provider_inputs") or [])
            if isinstance(item, dict) and isinstance(item.get("key"), str)
        ]
        cause = {
            "draw_cause_kind": raw_cause.get("draw_cause_kind"),
            "draw_cause": raw_cause.get("draw_cause"),
            "history_recorded": bool(raw_cause.get("history_recorded", False)),
            "ancestry": ancestry,
            "provider_inputs": provider_inputs,
        }

    raw_unknown = explanation.get("unknown")
    unknown = [u for u in raw_unknown if isinstance(u, str)] if isinstance(raw_unknown, list) else []

    return {
        "version": version,
        "allocated_bounds": allocated_bounds,
        "winning_style": winning_style,
        "cause": cause,
        "unknown": unknown,
    }


def parse_offer(description: dict[str, Any]) -> dict[str, Any] | None:
    site = description.get("edit_site")
    if not isinstance(site, dict):
        return None
    mode = site.get("mode")
    if mode not in ("apply", "undo"):
        raise ProtocolError("invalid", f"unknown edit_site mode {mode!r}")
    choices: list[dict[str, str]] = []
    if mode == "apply":
        raw_choices = site.get("choices")
        intents = site.get("intents")
        if not isinstance(raw_choices, list) or not isinstance(intents, dict):
            raise ProtocolError("invalid", "malformed edit_site choices/intents")
        if len(raw_choices) != len(intents):
            raise ProtocolError("invalid", "choices/intents length mismatch")
        seen: set[str] = set()
        for key in raw_choices:
            if not isinstance(key, str) or not key or key in seen:
                raise ProtocolError("ambiguous", f"duplicate or invalid choice key {key!r}")
            intent = intents.get(key)
            if not isinstance(intent, str) or not intent.strip():
                raise ProtocolError("invalid", f"missing intent for choice {key!r}")
            seen.add(key)
            choices.append({"key": key, "intent": intent})
    return {
        "mode": mode,
        "method": site.get("method"),
        "site": site.get("site"),
        "field": site.get("field"),
        "choices": choices,
        "request": site.get("request"),
    }


def wait_until_ready(
    conn: PublicConnection,
    *,
    timeout_s: float = 10.0,
    poll_s: float = 0.02,
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout_s
    while True:
        status = conn.call({"method": "status"})
        if status.get("state") == "ready":
            return status
        if time.monotonic() >= deadline:
            raise ProtocolError("timeout", f"Window never became ready: {status}")
        time.sleep(poll_s)


def inspect_pick(conn: PublicConnection) -> dict[str, Any]:
    """Read-only discovery and explanation on the picked target (picked_owner or picked_layout)."""
    description = conn.call({"method": "describe"})
    scope = description.get("scope")
    if description.get("version") != 1 or scope not in ("picked_owner", "picked_layout"):
        raise ProtocolError("invalid", "unexpected protocol version or scope")
    is_layout = scope == "picked_layout"
    assert_advertised(description, {"method": "status"})
    status = conn.call({"method": "status"})
    if status.get("state") != "ready":
        raise ProtocolError("refused", f"session state is {status.get('state')}")
    if status.get("current") is not True:
        raise ProtocolError("stale", "status is not current")
    revision = status.get("revision")
    if not isinstance(revision, str) or not revision:
        raise ProtocolError("invalid", "missing status revision")

    assert_advertised(description, {"method": "picked"})
    picked = conn.call({"method": "picked"})
    if picked.get("revision") != revision:
        raise ProtocolError("stale", "picked revision drifted")

    if is_layout:
        if picked.get("permission") != "none" or picked.get("scope") != "picked_layout":
            raise ProtocolError("invalid", "picked_layout permission mismatch")
        explain_req = {
            "method": "explain",
            "revision": revision,
        }
    else:
        item = picked.get("item") or {}
        if item.get("ambiguous") is not False:
            raise ProtocolError("ambiguous", "picked item is ambiguous")
        explain_req = {
            "method": "explain",
            "owner": picked["owner"],
            "action": item["action"],
            "id": item["id"],
            "revision": revision,
        }
    assert_advertised(description, explain_req)
    explanation = conn.call(explain_req)
    return {
        "description": description,
        "status": status,
        "picked": picked,
        "explanation": explanation,
        "diagnosis": diagnose_layout(explanation),
        "causal": extract_causal(explanation),
        "offer": parse_offer(description),
        "goal": status.get("goal", ""),
        "revision": revision,
        "scope": scope,
    }


def publish_explanation(
    conn: PublicConnection,
    inspection: dict[str, Any],
    summary: str,
) -> dict[str, Any]:
    req = {
        "method": "publish_explanation",
        "revision": inspection["revision"],
        "summary": summary.strip()[:512],
    }
    assert_advertised(inspection["description"], req)
    return conn.call(req)


def propose_choice(
    conn: PublicConnection,
    inspection: dict[str, Any],
    change_key: str,
) -> dict[str, Any]:
    offer = inspection["offer"]
    if not offer or offer["mode"] != "apply":
        raise ProtocolError("refused", "no apply offer available")
    matched = next((c for c in offer["choices"] if c["key"] == change_key), None)
    if matched is None:
        raise ProtocolError("no_match", f"choice {change_key!r} is not offered")
    is_layout = inspection["description"].get("scope") == "picked_layout"
    if is_layout:
        req = {
            "method": "propose_site",
            "revision": inspection["revision"],
        }
        query_req: dict[str, Any] = {"method": "query"}
    else:
        picked = inspection["picked"]
        item = picked["item"]
        req = {
            "method": "propose_site",
            "owner": picked["owner"],
            "action": item["action"],
            "id": item["id"],
            "revision": inspection["revision"],
            "change": change_key,
        }
        query_req = {
            "method": "query",
            "owner": picked["owner"],
            "action": item["action"],
            "id": item["id"],
        }
    assert_advertised(inspection["description"], req)
    ack = conn.call(req)
    if ack.get("proposed") is not True or ack.get("revision") != inspection["revision"]:
        raise ProtocolError("invalid", f"bad proposal ack: {ack}")
    return {
        "proposal": ack["proposal"],
        "revision": inspection["revision"],
        "description": inspection["description"],
        "query": query_req,
        "confirmation": {
            "site": offer["site"],
            "change": matched["key"],
            "intent": matched["intent"],
        },
    }


def propose_undo(
    conn: PublicConnection,
    inspection: dict[str, Any],
) -> dict[str, Any]:
    offer = inspection["offer"]
    if not offer or offer["mode"] != "undo":
        raise ProtocolError("refused", "no undo offer available")
    is_layout = inspection["description"].get("scope") == "picked_layout"
    if is_layout:
        req = {
            "method": "propose_site_undo",
            "revision": inspection["revision"],
        }
        query_req: dict[str, Any] = {"method": "query"}
    else:
        picked = inspection["picked"]
        item = picked["item"]
        req = {
            "method": "propose_site_undo",
            "owner": picked["owner"],
            "action": item["action"],
            "id": item["id"],
            "revision": inspection["revision"],
        }
        query_req = {
            "method": "query",
            "owner": picked["owner"],
            "action": item["action"],
            "id": item["id"],
        }
    assert_advertised(inspection["description"], req)
    ack = conn.call(req)
    if ack.get("proposed") is not True or ack.get("revision") != inspection["revision"]:
        raise ProtocolError("invalid", f"bad undo proposal ack: {ack}")
    return {
        "proposal": ack["proposal"],
        "revision": inspection["revision"],
        "description": inspection["description"],
        "query": query_req,
        "confirmation": None,
    }


def check_outcome(
    conn: PublicConnection,
    proposal: dict[str, Any],
) -> dict[str, Any]:
    """Check receipt and verify post-reload query + explain when loaded."""
    req = {
        "method": "outcome",
        "proposal": proposal["proposal"],
        "revision": proposal["revision"],
    }
    assert_advertised(proposal["description"], req)
    result = conn.call(req)
    state = result.get("state")
    written = result.get("written")
    if result.get("presentation") != "unsupported":
        raise ProtocolError("invalid", "unexpected presentation value")
    if state in ("queued", "written"):
        return {"status": "pending", "outcome": result}
    if state in ("denied", "conflict", "superseded", "load_failed"):
        return {"status": "rejected", "outcome": result}
    if (
        state != "loaded"
        or written is not True
        or result.get("draw") not in ("observed", "unobserved")
    ):
        raise ProtocolError("invalid", f"unexpected outcome payload: {result}")

    loaded_rev = result.get("loaded_revision")
    if not isinstance(loaded_rev, str) or not loaded_rev or loaded_rev == proposal["revision"]:
        raise ProtocolError("stale", "loaded_revision did not advance")
    if result.get("confirmation") != proposal["confirmation"]:
        raise ProtocolError("invalid", f"confirmation mismatch: {result.get('confirmation')}")

    live = conn.call(proposal["query"])
    if live.get("revision") != loaded_rev:
        raise ProtocolError("stale", "live query revision does not match loaded_revision")
    explain_req = {
        **proposal["query"],
        "method": "explain",
        "revision": loaded_rev,
    }
    explanation = conn.call(explain_req)
    return {
        "status": "loaded",
        "outcome": result,
        "live": live,
        "explanation": explanation,
        "diagnosis": diagnose_layout(explanation),
        "causal": extract_causal(explanation),
    }


def wait_for_outcome(
    conn: PublicConnection,
    proposal: dict[str, Any],
    *,
    timeout_s: float = 15.0,
    poll_s: float = 0.03,
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout_s
    while True:
        checked = check_outcome(conn, proposal)
        if checked["status"] != "pending":
            return checked
        if time.monotonic() >= deadline:
            raise ProtocolError("timeout", f"Proposal stayed pending: {checked['outcome']}")
        time.sleep(poll_s)
