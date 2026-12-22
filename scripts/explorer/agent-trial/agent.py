"""Unfamiliar agent backends given ONLY a public connection and free-form goal.

No repository paths, component names, source text, or hardcoded thresholds are
supplied to any backend. Backends:
  - heuristic: deterministic zero-knowledge intent evaluator for repeatable controls
  - llm: real LLM via --llm-cmd or OpenAI / Anthropic / Gemini API env vars
  - interactive: terminal steering loop for live GPUI / Rune sessions
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import urllib.request
from typing import Any

from protocol import (
    PublicConnection,
    check_outcome,
    inspect_pick,
    propose_choice,
    propose_undo,
    publish_explanation,
    wait_until_ready,
)

_EXPLAIN_ONLY_PATTERNS = (
    r"\bexplain only\b",
    r"\bonly explain\b",
    r"\bjust explain\b",
    r"\bjust tell me\b",
    r"\bleave\b.{0,24}\bunchanged\b",
    r"\bdo not change\b",
    r"\bdon't change\b",
    r"\bdont change\b",
    r"\bwithout changing\b",
    r"\bno change\b",
    r"\bno edit\b",
    r"\bread[- ]only\b",
    r"\bdo not edit\b",
    r"\bdon't edit\b",
)

_UNDO_PATTERNS = (
    r"\bundo\b",
    r"\brestore\b",
    r"\brevert\b",
    r"\broll ?back\b",
    r"\bput .{0,20}back\b",
)

_CHANGE_PATTERNS = (
    r"\bkeep .{0,30}visible\b",
    r"\bshow\b",
    r"\bmake .{0,24}visible\b",
    r"\bsee\b.{0,30}\b(size|sizes|how big|value|detail)\b",
    r"\bfix\b",
    r"\bchange\b",
    r"\blower\b",
    r"\badjust\b",
    r"\bdisplay\b",
)


def classify_intent(goal: str) -> str:
    """Classify a free-form natural-language request into explain_only | undo | change."""
    text = " ".join(goal.strip().lower().split())
    if not text:
        return "explain_only"
    if any(re.search(pat, text) for pat in _EXPLAIN_ONLY_PATTERNS):
        return "explain_only"
    if any(re.search(pat, text) for pat in _UNDO_PATTERNS):
        return "undo"
    if any(re.search(pat, text) for pat in _CHANGE_PATTERNS):
        return "change"
    return "explain_only"


def _extract_threshold(intent_text: str) -> float | None:
    match = re.search(r"\b(\d+(?:\.\d+)?)\s*(?:pt|pts|points?)\b", intent_text, re.IGNORECASE)
    if not match:
        match = re.search(r"\b(\d+(?:\.\d+)?)\b", intent_text)
    return float(match.group(1)) if match else None


def _causal_notes(causal: dict[str, Any] | None) -> str:
    """Format concise, strictly honest causal details from v2 explain replies."""
    if not isinstance(causal, dict):
        return ""
    notes: list[str] = []
    bounds = causal.get("allocated_bounds")
    if isinstance(bounds, dict):
        if bounds.get("clipped"):
            edges = bounds.get("clipped_edges") or []
            edge_str = f" ({', '.join(edges)})" if edges else ""
            notes.append(f"Row bounds are clipped{edge_str}.")
        if bounds.get("label_clipped") is True:
            notes.append("A descendant label is clipped.")
        if bounds.get("occluded") is True:
            notes.append("The element is occluded by a later-painted layer.")
    style = causal.get("winning_style")
    if isinstance(style, dict) and style.get("winners"):
        top = style["winners"][0]
        notes.append(
            f"Style winner: {top['property']}={top['value']} ({top['tier']} {top['selector']})."
        )
    cause = causal.get("cause")
    if isinstance(cause, dict):
        if cause.get("history_recorded") and cause.get("ancestry"):
            chain = " -> ".join(
                step.get("cause_kind") or step["kind"] for step in cause["ancestry"][-4:]
            )
            notes.append(f"Draw ancestry: {chain}.")
        elif cause.get("draw_cause"):
            notes.append(f"Draw cause: {cause['draw_cause']}.")
    unknown = causal.get("unknown") or []
    if unknown:
        notes.append(f"Unknown: {', '.join(unknown[:4])}.")
    return (" " + " ".join(notes)) if notes else ""


def _summarize_diagnosis(
    diagnosis: dict[str, Any],
    *,
    causal: dict[str, Any] | None = None,
    restraint: bool = False,
) -> str:
    kind = diagnosis.get("kind")
    extra = _causal_notes(causal)
    if kind == "hidden":
        width = int(diagnosis["width"]) if diagnosis["width"].is_integer() else diagnosis["width"]
        minimum = (
            int(diagnosis["minimum"]) if diagnosis["minimum"].is_integer() else diagnosis["minimum"]
        )
        suffix = " Leaving the layout unchanged as requested." if restraint else ""
        base = (
            f"The {diagnosis['feature']} value is present but hidden because the pane width "
            f"({width} pt) is below the {minimum} pt threshold.{suffix}"
        )
        return (base + extra)[:512]
    if kind == "visible":
        width = int(diagnosis["width"]) if diagnosis["width"].is_integer() else diagnosis["width"]
        minimum = (
            int(diagnosis["minimum"]) if diagnosis["minimum"].is_integer() else diagnosis["minimum"]
        )
        base = (
            f"The {diagnosis['feature']} value is already visible at {width} pt "
            f"(threshold {minimum} pt). No layout change is needed."
        )
        return (base + extra)[:512]
    if kind == "missing_value":
        base = (
            "The selected item has no declared value for this layout rule, so hiding by pane "
            "width is not the cause. No layout change is needed."
        )
        return (base + extra)[:512]
    return ("Layout evidence is incomplete or unknown. Leaving the layout unchanged." + extra)[:512]


def decide_heuristic(inspection: dict[str, Any], goal: str | None = None) -> dict[str, Any]:
    """Choose an action using ONLY public inspection evidence and free-form goal."""
    text = goal if goal is not None else inspection.get("goal", "")
    intent = classify_intent(text)
    diagnosis = inspection["diagnosis"]
    causal = inspection.get("causal")
    offer = inspection["offer"]

    if intent == "explain_only":
        return {
            "action": "explain_only",
            "change": None,
            "summary": _summarize_diagnosis(diagnosis, causal=causal, restraint=True),
        }

    if intent == "undo":
        if offer and offer["mode"] == "undo":
            return {
                "action": "propose_undo",
                "change": None,
                "summary": "Proposing the host-authorized undo to restore the previous layout.",
            }
        return {
            "action": "explain_only",
            "change": None,
            "summary": "No undo offer is currently available on this selection.",
        }

    # Change / show intent:
    # 1. Private picked_layout relocation offer (e.g. Relay narrow sidebar where
    #    threshold=0 keeps time inline and host offers one bounded relocation).
    if (
        offer
        and offer["mode"] == "apply"
        and len(offer["choices"]) == 1
        and offer["choices"][0]["key"] == "threshold"
        and diagnosis["kind"] in ("visible", "hidden")
    ):
        chosen = offer["choices"][0]
        return {
            "action": "propose_choice",
            "change": chosen["key"],
            "summary": (
                f"Proposing {chosen['key']} ({chosen['intent']}) for {diagnosis['feature']} "
                f"at {int(diagnosis['width'])} pt."
            ),
        }

    # 2. Multi-choice threshold offer (e.g. Explorer file_size hidden at narrow width):
    #    only propose when hidden and a valid choice fits width.
    if diagnosis["kind"] != "hidden":
        return {
            "action": "explain_only",
            "change": None,
            "summary": _summarize_diagnosis(diagnosis, causal=causal, restraint=False),
        }

    if not offer or offer["mode"] != "apply" or not offer["choices"]:
        return {
            "action": "explain_only",
            "change": None,
            "summary": (
                _summarize_diagnosis(diagnosis, causal=causal, restraint=False)
                + " No edit choice is currently offered."
            )[:512],
        }

    pane_width = diagnosis["width"]
    ranked: list[tuple[float, str, str]] = []
    for entry in offer["choices"]:
        value = _extract_threshold(entry["intent"])
        if value is not None and value <= pane_width:
            ranked.append((value, entry["key"], entry["intent"]))
    if not ranked:
        return {
            "action": "explain_only",
            "change": None,
            "summary": "None of the offered thresholds fit the current pane width.",
        }
    # Pick the largest valid threshold <= pane width to minimize filename-space loss.
    ranked.sort(key=lambda item: item[0])
    chosen_value, chosen_key, chosen_intent = ranked[-1]
    return {
        "action": "propose_choice",
        "change": chosen_key,
        "summary": (
            f"Proposing {chosen_key} ({chosen_intent}) to reveal {diagnosis['feature']} "
            f"at {int(pane_width)} pt while preserving as much label space as possible "
            f"(largest fitting threshold: {int(chosen_value)} pt)."
        ),
    }


def _llm_prompt(inspection: dict[str, Any], goal: str) -> dict[str, Any]:
    return {
        "system": (
            "You are an unfamiliar agent connected to a live desktop app over a restricted "
            "public inspection protocol. You have NO access to source code or files.\n"
            "Rules:\n"
            "1. If the user asks only for an explanation or to leave the layout unchanged, "
            'respond with action "explain_only" and change null.\n'
            "2. If diagnosis.kind is 'missing_value' or 'unknown', or if offer is null, no edit is "
            'needed: respond with action "explain_only" and change null.\n'
            "3. Only propose an edit ('propose_choice' with a key from offer.choices, or "
            "'propose_undo' when the user asks to undo/restore and offer.mode is 'undo') "
            "when warranted by both the user's request and the diagnosis (including a single "
            "'threshold' narrow-layout relocation offer when advertised by the host).\n"
            "4. When multiple thresholds fit diagnosis.width, prefer the largest threshold "
            "that is <= diagnosis.width to preserve filename space.\n"
            "5. If causal fields (allocated_bounds, winning_style, cause) are present, cite "
            "observed clipping/style/cause facts concisely and never claim any item listed "
            "in causal.unknown was observed.\n"
            'Reply with ONLY one JSON object: {"action":"explain_only"|"propose_choice"|"propose_undo",'
            '"change":string|null,"summary":string}'
        ),
        "user": {
            "goal": goal,
            "diagnosis": inspection["diagnosis"],
            "causal": inspection.get("causal"),
            "offer": inspection["offer"],
            "picked_action": (inspection["picked"].get("item") or {}).get("action"),
        },
    }


def _parse_llm_json(raw: str) -> dict[str, Any]:
    text = raw.strip()
    if text.startswith("```"):
        text = re.sub(r"^```(?:json)?\s*|\s*```$", "", text, flags=re.DOTALL).strip()
    data = json.loads(text)
    if not isinstance(data, dict) or data.get("action") not in (
        "explain_only",
        "propose_choice",
        "propose_undo",
    ):
        raise ValueError(f"Invalid LLM decision JSON: {data!r}")
    return {
        "action": data["action"],
        "change": data.get("change"),
        "summary": str(data.get("summary") or "Decision completed.").strip()[:512],
    }


def decide_llm(
    inspection: dict[str, Any],
    goal: str | None = None,
    *,
    llm_cmd: str | None = None,
) -> dict[str, Any]:
    """Query a real external LLM using ONLY public inspection evidence."""
    text = goal if goal is not None else inspection.get("goal", "")
    prompt = _llm_prompt(inspection, text)

    if llm_cmd:
        proc = subprocess.run(
            llm_cmd,
            shell=True,
            input=json.dumps(prompt),
            text=True,
            capture_output=True,
            timeout=60,
            check=True,
        )
        return _parse_llm_json(proc.stdout)

    if os.environ.get("OPENAI_API_KEY"):
        base = os.environ.get("OPENAI_BASE_URL", "https://api.openai.com/v1").rstrip("/")
        model = os.environ.get("OPENAI_MODEL", "gpt-4o-mini")
        body = json.dumps({
            "model": model,
            "temperature": 0,
            "response_format": {"type": "json_object"},
            "messages": [
                {"role": "system", "content": prompt["system"]},
                {"role": "user", "content": json.dumps(prompt["user"])},
            ],
        }).encode()
        req = urllib.request.Request(
            f"{base}/chat/completions",
            data=body,
            headers={
                "Content-Type": "application/json",
                "Authorization": f"Bearer {os.environ['OPENAI_API_KEY']}",
            },
        )
        with urllib.request.urlopen(req, timeout=60) as resp:
            payload = json.loads(resp.read().decode())
        return _parse_llm_json(payload["choices"][0]["message"]["content"])

    if os.environ.get("ANTHROPIC_API_KEY"):
        model = os.environ.get("ANTHROPIC_MODEL", "claude-3-5-haiku-latest")
        body = json.dumps({
            "model": model,
            "max_tokens": 300,
            "system": prompt["system"],
            "messages": [{"role": "user", "content": json.dumps(prompt["user"])}],
        }).encode()
        req = urllib.request.Request(
            "https://api.anthropic.com/v1/messages",
            data=body,
            headers={
                "Content-Type": "application/json",
                "x-api-key": os.environ["ANTHROPIC_API_KEY"],
                "anthropic-version": "2023-06-01",
            },
        )
        with urllib.request.urlopen(req, timeout=60) as resp:
            payload = json.loads(resp.read().decode())
        return _parse_llm_json(payload["content"][0]["text"])

    if os.environ.get("GEMINI_API_KEY"):
        model = os.environ.get("GEMINI_MODEL", "gemini-2.5-flash")
        url = (
            f"https://generativelanguage.googleapis.com/v1beta/models/{model}"
            f":generateContent?key={os.environ['GEMINI_API_KEY']}"
        )
        body = json.dumps({
            "system_instruction": {"parts": [{"text": prompt["system"]}]},
            "contents": [{"parts": [{"text": json.dumps(prompt["user"])}]}],
            "generationConfig": {"responseMimeType": "application/json", "temperature": 0},
        }).encode()
        req = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=60) as resp:
            payload = json.loads(resp.read().decode())
        return _parse_llm_json(payload["candidates"][0]["content"]["parts"][0]["text"])

    raise RuntimeError(
        "No LLM configured. Pass --llm-cmd '<cmd>' or set OPENAI_API_KEY, "
        "ANTHROPIC_API_KEY, or GEMINI_API_KEY."
    )


def execute_turn(
    conn: PublicConnection,
    *,
    backend: str = "heuristic",
    goal_override: str | None = None,
    llm_cmd: str | None = None,
) -> dict[str, Any]:
    """Run one complete inspect -> decide -> act turn on a public connection."""
    inspection = inspect_pick(conn)
    goal = goal_override if goal_override is not None else inspection["goal"]
    if backend == "heuristic":
        decision = decide_heuristic(inspection, goal)
    elif backend == "llm":
        decision = decide_llm(inspection, goal, llm_cmd=llm_cmd)
    else:
        raise ValueError(f"Unsupported automated backend {backend!r}")

    proposal = None
    published = None
    if decision["action"] == "explain_only":
        published = publish_explanation(conn, inspection, decision["summary"])
    elif decision["action"] == "propose_choice":
        proposal = propose_choice(conn, inspection, decision["change"])
    elif decision["action"] == "propose_undo":
        proposal = propose_undo(conn, inspection)

    return {
        "goal": goal,
        "inspection": inspection,
        "decision": decision,
        "proposal": proposal,
        "published": published,
    }


def interactive_loop(
    conn: PublicConnection,
    *,
    backend: str = "heuristic",
    llm_cmd: str | None = None,
) -> None:
    """Interactive terminal loop to steer a live GPUI or Rune window."""
    print("Connected to live_explorer public WindowAgent v1 protocol.")
    print("Commands: status | inspect | auto | explain <text> | propose <key> | undo | outcome | quit")
    last_inspection: dict[str, Any] | None = None
    last_proposal: dict[str, Any] | None = None
    while True:
        try:
            raw = input("agent> ").strip()
        except EOFError:
            break
        if not raw:
            continue
        cmd, _, rest = raw.partition(" ")
        try:
            if cmd in ("quit", "exit", "q"):
                break
            if cmd == "status":
                print(json.dumps(conn.call({"method": "status"}), indent=2))
            elif cmd == "inspect":
                wait_until_ready(conn, timeout_s=2.0)
                last_inspection = inspect_pick(conn)
                print(json.dumps({
                    "goal": last_inspection["goal"],
                    "revision": last_inspection["revision"],
                    "diagnosis": last_inspection["diagnosis"],
                    "causal": last_inspection.get("causal"),
                    "offer": last_inspection["offer"],
                }, indent=2))
            elif cmd == "auto":
                wait_until_ready(conn, timeout_s=2.0)
                turn = execute_turn(
                    conn,
                    backend=backend,
                    goal_override=rest or None,
                    llm_cmd=llm_cmd,
                )
                last_inspection = turn["inspection"]
                last_proposal = turn["proposal"]
                print(json.dumps({
                    "goal": turn["goal"],
                    "diagnosis": turn["inspection"]["diagnosis"],
                    "decision": turn["decision"],
                    "proposed": turn["proposal"]["proposal"] if turn["proposal"] else None,
                }, indent=2))
            elif cmd == "explain":
                if not last_inspection:
                    last_inspection = inspect_pick(conn)
                summary = rest.strip() or _summarize_diagnosis(
                    last_inspection["diagnosis"], restraint=True
                )
                print(json.dumps(publish_explanation(conn, last_inspection, summary), indent=2))
            elif cmd == "propose":
                if not last_inspection:
                    last_inspection = inspect_pick(conn)
                key = rest.strip()
                last_proposal = propose_choice(conn, last_inspection, key)
                print(json.dumps({"proposed": last_proposal["proposal"]}, indent=2))
            elif cmd == "undo":
                if not last_inspection:
                    last_inspection = inspect_pick(conn)
                last_proposal = propose_undo(conn, last_inspection)
                print(json.dumps({"proposed": last_proposal["proposal"]}, indent=2))
            elif cmd == "outcome":
                if not last_proposal:
                    print("No proposal recorded yet.")
                else:
                    print(json.dumps(check_outcome(conn, last_proposal), indent=2))
            else:
                print(f"Unknown command: {cmd}")
        except Exception as exc:  # noqa: BLE001
            print(f"error: {exc}")
