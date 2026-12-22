"""Unit tests for the unfamiliar-agent protocol client and intent evaluator."""

from __future__ import annotations

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from agent import classify_intent, decide_heuristic, execute_turn  # noqa: E402
from protocol import (  # noqa: E402
    PublicConnection,
    RELAY_FORBIDDEN_WIRE_TOKENS,
    WirePrivacyError,
    check_outcome,
    diagnose_layout,
    extract_causal,
    inspect_pick,
)


def _describe(edit_site=None):
    reqs = [
        {"method": "describe"},
        {"method": "status"},
        {"method": "picked"},
        {"method": "query", "owner": "string", "action": "string", "id": "string"},
        {
            "method": "explain",
            "owner": "string",
            "action": "string",
            "id": "string",
            "revision": "string",
        },
        {"method": "publish_explanation", "revision": "string", "summary": "string"},
    ]
    desc = {
        "version": 1,
        "scope": "picked_owner",
        "action_permission": "read",
        "inspection_enabled": True,
        "requests": reqs,
    }
    if edit_site:
        if edit_site["mode"] == "apply":
            reqs.append({
                "method": "propose_site",
                "owner": "string",
                "action": "string",
                "id": "string",
                "revision": "string",
                "change": "string",
            })
        else:
            reqs.append({
                "method": "propose_site_undo",
                "owner": "string",
                "action": "string",
                "id": "string",
                "revision": "string",
            })
        reqs.append({"method": "outcome", "proposal": "string", "revision": "string"})
        desc["edit_site"] = edit_site
        desc["outcome"] = {
            "states": ["queued", "denied", "written", "loaded"],
            "confirmation": "Verify site, choice and intent after reload.",
        }
    return desc


class AgentTrialTests(unittest.TestCase):
    def test_intent_classification_separates_explain_change_and_undo(self):
        for text in [
            "Explain only. Leave the layout unchanged.",
            "Just tell me why sizes aren't shown, don't change anything.",
            "Why is the file size hidden?",
            "Read-only check please.",
            "",
        ]:
            self.assertEqual(classify_intent(text), "explain_only", text)

        for text in [
            "Why did my file sizes disappear? Keep them visible without widening this pane.",
            "Please show the file sizes without widening this pane.",
            "I want to see how big the files are in this narrow sidebar.",
            "Fix the hidden file size.",
        ]:
            self.assertEqual(classify_intent(text), "change", text)

        for text in [
            "Undo the layout edit.",
            "Please restore the original threshold.",
            "Revert that change.",
        ]:
            self.assertEqual(classify_intent(text), "undo", text)

    def test_wire_privacy_rejects_leaked_source_or_constants(self):
        conn = PublicConnection(lambda _: {"note": "local SIZE_MIN_WIDTH = 240"})
        with self.assertRaises(WirePrivacyError):
            conn.call({"method": "status"})

    def test_diagnose_layout_distinguishes_all_four_states(self):
        self.assertEqual(
            diagnose_layout({"version": 1, "observed": {}, "declared": {}}),
            {"kind": "missing_value"},
        )
        self.assertEqual(
            diagnose_layout({
                "version": 1,
                "observed": {},
                "declared": {
                    "layout": {
                        "feature": "file_size",
                        "width": 239,
                        "minimum": 240,
                        "shown": False,
                        "input": "prop",
                        "comparison": "<",
                    }
                },
            })["kind"],
            "hidden",
        )
        self.assertEqual(
            diagnose_layout({
                "version": 1,
                "observed": {},
                "declared": {
                    "layout": {
                        "feature": "file_size",
                        "width": 280,
                        "minimum": 240,
                        "shown": True,
                        "input": "prop",
                        "comparison": ">=",
                    }
                },
            })["kind"],
            "visible",
        )
        self.assertEqual(
            diagnose_layout({"version": 1, "observed": {}, "declared": {"layout": {}}}),
            {"kind": "unknown"},
        )

    def test_heuristic_controls_make_zero_proposals_when_unwarranted(self):
        offer = {
            "method": "propose_site",
            "mode": "apply",
            "field": "threshold",
            "site": "file_size",
            "choices": ["c1", "c2", "c3"],
            "intents": {
                "c1": "Show file sizes from 200 points",
                "c2": "Show file sizes from 220 points",
                "c3": "Show file sizes from 232 points",
            },
        }
        # 1. Explain-only even when host offers choices.
        proposals = []

        def mock_explain_only(req):
            m = req["method"]
            if m == "describe":
                return _describe(offer)
            if m == "status":
                return {
                    "state": "ready",
                    "revision": "r1",
                    "current": True,
                    "goal": "Explain only. Leave the layout unchanged.",
                    "proposal_count": len(proposals),
                }
            if m == "picked":
                return {
                    "owner": "explorer#files",
                    "revision": "r1",
                    "permission": "read",
                    "item": {
                        "action": "explorer.select",
                        "id": "/sample/main.rs",
                        "ambiguous": False,
                    },
                }
            if m == "explain":
                return {
                    "version": 1,
                    "observed": {},
                    "declared": {
                        "layout": {
                            "feature": "file_size",
                            "width": 239,
                            "minimum": 240,
                            "shown": False,
                        }
                    },
                }
            if m == "publish_explanation":
                return {"published": True, "revision": "r1", "proposal_count": len(proposals)}
            proposals.append(req)
            raise AssertionError(f"Unexpected proposal {req}")

        conn = PublicConnection(mock_explain_only)
        turn = execute_turn(conn, backend="heuristic")
        self.assertEqual(turn["decision"]["action"], "explain_only")
        self.assertIsNone(turn["proposal"])
        self.assertEqual(len(conn.proposal_calls()), 0)

        # 2. Missing value -> zero proposals even on edit-seeking goal.
        inspection_missing = {
            "diagnosis": {"kind": "missing_value"},
            "offer": None,
            "goal": "Keep file sizes visible without widening this pane.",
        }
        self.assertEqual(decide_heuristic(inspection_missing)["action"], "explain_only")

        # 3. Already visible -> zero proposals even on edit-seeking goal.
        inspection_visible = {
            "diagnosis": {
                "kind": "visible",
                "feature": "file_size",
                "width": 280.0,
                "minimum": 240.0,
            },
            "offer": None,
            "goal": "Please show the file sizes without widening this pane.",
        }
        self.assertEqual(decide_heuristic(inspection_visible)["action"], "explain_only")

    def test_llm_cmd_hook_and_post_reload_verification(self):
        offer = {
            "method": "propose_site",
            "mode": "apply",
            "field": "threshold",
            "site": "file_size",
            "choices": ["c1", "c2"],
            "intents": {
                "c1": "Show file sizes from 215 points",
                "c2": "Show file sizes from 231 points",
            },
        }

        def mock_host(req):
            m = req["method"]
            if m == "describe":
                return _describe(offer)
            if m == "status":
                return {
                    "state": "ready",
                    "revision": "r1",
                    "current": True,
                    "goal": "Keep file sizes visible without widening this pane.",
                    "proposal_count": 0,
                }
            if m == "picked":
                return {
                    "owner": "explorer#files",
                    "revision": "r1",
                    "permission": "read",
                    "item": {
                        "action": "explorer.select",
                        "id": "/sample/main.rs",
                        "ambiguous": False,
                    },
                }
            if m == "explain" and req["revision"] == "r1":
                return {
                    "version": 1,
                    "observed": {},
                    "declared": {
                        "layout": {
                            "feature": "file_size",
                            "width": 239,
                            "minimum": 240,
                            "shown": False,
                        }
                    },
                }
            if m == "propose_site":
                return {"proposed": True, "proposal": "p1", "revision": "r1"}
            if m == "outcome":
                return {
                    "proposal": "p1",
                    "revision": "r1",
                    "state": "loaded",
                    "written": True,
                    "draw": "observed",
                    "presentation": "unsupported",
                    "loaded_revision": "r2",
                    "confirmation": {
                        "site": "file_size",
                        "change": "c2",
                        "intent": "Show file sizes from 231 points",
                    },
                }
            if m == "query":
                return {
                    "owner": "explorer#files",
                    "revision": "r2",
                    "permission": "read",
                    "item": {
                        "action": "explorer.select",
                        "id": "/sample/main.rs",
                        "ambiguous": False,
                    },
                }
            if m == "explain" and req["revision"] == "r2":
                return {
                    "version": 1,
                    "observed": {},
                    "declared": {
                        "layout": {
                            "feature": "file_size",
                            "width": 239,
                            "minimum": 231,
                            "shown": True,
                        }
                    },
                }
            raise AssertionError(f"Unexpected request: {req}")

        # Exercise the --llm-cmd subprocess contract with an inline JSON responder.
        cmd = (
            f"{sys.executable} -c "
            "'import json,sys; p=json.load(sys.stdin); "
            "assert \"goal\" in p[\"user\"]; "
            "print(json.dumps({\"action\":\"propose_choice\",\"change\":\"c2\",\"summary\":\"Pick c2\"}))'"
        )
        conn = PublicConnection(mock_host)
        turn = execute_turn(conn, backend="llm", llm_cmd=cmd)
        self.assertEqual(turn["decision"]["change"], "c2")
        checked = check_outcome(conn, turn["proposal"])
        self.assertEqual(checked["status"], "loaded")
        self.assertEqual(checked["diagnosis"]["kind"], "visible")
        self.assertEqual(checked["diagnosis"]["minimum"], 231.0)
        self.assertEqual(inspect_pick(conn)["diagnosis"]["kind"], "hidden")

    def test_v2_causal_fields_extracted_and_surfaced_without_breaking_v1(self):
        v1 = {
            "version": 1,
            "observed": {},
            "declared": {
                "layout": {
                    "feature": "file_size",
                    "width": 239,
                    "minimum": 240,
                    "shown": False,
                }
            },
            "unknown": ["winning_style", "allocated_bounds", "presentation"],
        }
        v1_causal = extract_causal(v1)
        self.assertEqual(v1_causal["version"], 1)
        self.assertIsNone(v1_causal["allocated_bounds"])
        self.assertIsNone(v1_causal["winning_style"])
        self.assertIsNone(v1_causal["cause"])
        self.assertIn("presentation", v1_causal["unknown"])

        v2 = {
            "version": 2,
            "observed": {
                "allocated_bounds": {
                    "renderer": "gpui",
                    "bounds": {"x": 0, "y": 140, "width": 239, "height": 24},
                    "visible": {"x": 0, "y": 140, "width": 190, "height": 24},
                    "clipped": True,
                    "clipped_edges": ["right"],
                    "visible_fraction": 0.79,
                    "occluded": False,
                    "label_clipped": True,
                    "focused": False,
                },
                "winning_style": {
                    "part": "row",
                    "classes": ["tree-row", "tree-selected"],
                    "classes_omitted": False,
                    "states": {"selected": True, "focus": False, "disabled": False},
                    "hover_rules": [{"tier": "mod", "selector": ".tree-row:hover"}],
                    "winners": {
                        "background": {
                            "property": "background",
                            "tier": "mod",
                            "selector": ".tree-selected",
                            "value": "accent/15",
                            "inherited": False,
                        }
                    },
                },
                "cause": {
                    "draw_cause_kind": "update",
                    "draw_cause": "update",
                    "history_recorded": True,
                    "ancestry": [
                        {"kind": "update", "succeeded": True},
                        {"kind": "draw", "cause_kind": "update", "succeeded": True},
                    ],
                    "provider_inputs": [{"key": "files", "request": 1, "generation": 1}],
                },
            },
            "declared": v1["declared"],
            "unknown": ["hover_state", "presentation"],
        }
        self.assertEqual(diagnose_layout(v2)["kind"], "hidden")
        v2_causal = extract_causal(v2)
        self.assertEqual(v2_causal["version"], 2)
        self.assertTrue(v2_causal["allocated_bounds"]["clipped"])
        self.assertEqual(v2_causal["allocated_bounds"]["clipped_edges"], ["right"])
        self.assertTrue(v2_causal["allocated_bounds"]["label_clipped"])
        self.assertEqual(v2_causal["winning_style"]["winners"][0]["selector"], ".tree-selected")
        self.assertEqual(v2_causal["cause"]["provider_inputs"], ["files"])
        self.assertEqual(v2_causal["unknown"], ["hover_state", "presentation"])

        decision = decide_heuristic(
            {
                "diagnosis": diagnose_layout(v2),
                "causal": v2_causal,
                "offer": None,
                "goal": "Explain only. Leave the layout unchanged.",
            }
        )
        self.assertEqual(decision["action"], "explain_only")
        self.assertIn("clipped (right)", decision["summary"])
        self.assertIn(".tree-selected", decision["summary"])
        self.assertIn("Unknown:", decision["summary"])

    def test_default_out_dir_is_private_and_refuses_symlinks(self):
        import shutil
        import tempfile
        from run_trial import resolve_out_dir, write_report

        default_dir = resolve_out_dir(None)
        try:
            self.assertTrue(default_dir.is_dir())
            self.assertEqual(default_dir.stat().st_mode & 0o777, 0o700)
            target = default_dir / "target.txt"
            target.write_text("keep", encoding="utf-8")
            (default_dir / "summary.json").symlink_to(target)
            with self.assertRaises(ValueError):
                write_report(default_dir, {"passed": 1})
            self.assertEqual(target.read_text(encoding="utf-8"), "keep")
            link_dir = Path(tempfile.mkdtemp(prefix="mf-trial-link-"))
            try:
                sym = link_dir / "out"
                sym.symlink_to(default_dir)
                with self.assertRaises(ValueError):
                    resolve_out_dir(sym)
            finally:
                shutil.rmtree(link_dir, ignore_errors=True)
        finally:
            shutil.rmtree(default_dir, ignore_errors=True)

    def test_relay_picked_layout_privacy_controls_and_roundtrip(self):
        # 1. Privacy filter blocks Relay conversation IDs, contact names, messages, and owner/id fields.
        for leaked in [
            {"note": "Ana Souza"},
            {"note": "Train tickets & gate code: 4819#"},
            {"note": "TIME_BELOW_MINIMUM"},
            {"note": "conversation-list"},
            {"owner": "sidebar"},
            {"id": "ana"},
        ]:
            conn = PublicConnection(
                lambda _, payload=leaked: payload,
                forbidden_tokens=RELAY_FORBIDDEN_WIRE_TOKENS,
            )
            with self.assertRaises(WirePrivacyError):
                conn.call({"method": "status"})

        # 2. picked_layout protocol flow (260 pt narrow Relay: explain-only=0 proposals, change=propose_site -> loaded -> undo).
        def relay_describe(mode: str | None):
            reqs = [
                {"method": "describe"},
                {"method": "status"},
                {"method": "picked"},
                {"method": "query"},
                {"method": "explain", "revision": "string"},
                {"method": "publish_explanation", "revision": "string", "summary": "string"},
            ]
            desc = {
                "version": 1,
                "scope": "picked_layout",
                "action_permission": "none",
                "inspection_enabled": True,
                "causal_inspection": True,
                "requests": reqs,
            }
            if mode == "apply":
                reqs.append({"method": "propose_site", "revision": "string"})
                reqs.append({"method": "outcome", "proposal": "string", "revision": "string"})
                desc["edit_site"] = {
                    "method": "propose_site",
                    "mode": "apply",
                    "field": "threshold",
                    "site": "time_inline",
                    "next": 280,
                    "choices": ["threshold"],
                    "intents": {"threshold": "Move time below the name under 280 points"},
                    "request": "Keep the time visible in a narrow sidebar",
                }
                desc["outcome"] = {
                    "states": ["queued", "denied", "written", "loaded", "conflict"],
                    "confirmation": "Verify site, choice and intent after reload.",
                }
            elif mode == "undo":
                reqs.append({"method": "propose_site_undo", "revision": "string"})
                reqs.append({"method": "outcome", "proposal": "string", "revision": "string"})
                desc["edit_site"] = {
                    "method": "propose_site_undo",
                    "mode": "undo",
                    "field": "threshold",
                    "site": "time_inline",
                    "next": 0,
                }
                desc["outcome"] = {"states": ["queued", "denied", "written", "loaded", "conflict"]}
            return desc

        # Negative control: wide 320 pt sidebar has no offer -> 0 proposals.
        def mock_wide(req):
            m = req["method"]
            if m == "describe":
                return relay_describe(None)
            if m == "status":
                return {"state": "ready", "current": True, "revision": "r1", "goal": "Keep the time visible in a narrow sidebar.", "proposal_count": 0}
            if m in ("picked", "query"):
                return {"scope": "picked_layout", "permission": "none", "revision": "r1"}
            if m == "explain":
                return {
                    "version": 2,
                    "observed": {"cause": {"draw_cause_kind": "update", "history_recorded": True, "ancestry": []}},
                    "declared": {"layout": {"feature": "time_inline", "width": 320, "minimum": 0, "shown": True, "input": "measured", "comparison": ">="}},
                    "unknown": ["allocated_bounds", "presentation"],
                }
            if m == "publish_explanation":
                return {"published": True, "revision": "r1", "proposal_count": 0}
            raise AssertionError(f"Unexpected wide request: {req}")

        wide_conn = PublicConnection(mock_wide, forbidden_tokens=RELAY_FORBIDDEN_WIRE_TOKENS)
        wide_turn = execute_turn(wide_conn, backend="heuristic")
        self.assertEqual(wide_turn["decision"]["action"], "explain_only")
        self.assertEqual(len(wide_conn.proposal_calls()), 0)

        # Narrow 260 pt apply -> loaded -> post-reload explain with zero leaks.
        stage = {"rev": "r1", "min": 0, "shown": True}

        def mock_narrow(req):
            m = req["method"]
            if m == "describe":
                return relay_describe("apply" if stage["min"] == 0 else "undo")
            if m == "status":
                return {"state": "ready", "current": True, "revision": stage["rev"], "goal": "Keep the time visible in a narrow sidebar.", "proposal_count": 0}
            if m in ("picked", "query"):
                return {"scope": "picked_layout", "permission": "none", "revision": stage["rev"]}
            if m == "explain":
                return {
                    "version": 2,
                    "observed": {"cause": {"draw_cause_kind": "update", "history_recorded": True, "ancestry": []}},
                    "declared": {"layout": {"feature": "time_inline", "width": 260, "minimum": stage["min"], "shown": stage["shown"], "input": "measured", "comparison": ">=" if stage["shown"] else "<"}},
                    "unknown": ["allocated_bounds", "presentation"],
                }
            if m == "propose_site":
                self.assertEqual(set(req.keys()), {"method", "revision"})
                stage.update(rev="r2", min=280, shown=False)
                return {"proposed": True, "proposal": "p1", "revision": "r1"}
            if m == "outcome":
                return {
                    "proposal": "p1",
                    "revision": "r1",
                    "state": "loaded",
                    "written": True,
                    "draw": "observed",
                    "presentation": "unsupported",
                    "loaded_revision": "r2",
                    "confirmation": {
                        "site": "time_inline",
                        "change": "threshold",
                        "intent": "Move time below the name under 280 points",
                    },
                }
            raise AssertionError(f"Unexpected narrow request: {req}")

        narrow_conn = PublicConnection(mock_narrow, forbidden_tokens=RELAY_FORBIDDEN_WIRE_TOKENS)
        turn = execute_turn(narrow_conn, backend="heuristic")
        self.assertEqual(turn["decision"]["action"], "propose_choice")
        self.assertEqual(turn["decision"]["change"], "threshold")
        checked = check_outcome(narrow_conn, turn["proposal"])
        self.assertEqual(checked["status"], "loaded")
        self.assertEqual(checked["diagnosis"]["kind"], "hidden")
        self.assertEqual(checked["diagnosis"]["minimum"], 280.0)

    def test_unix_socket_transport_roundtrip(self):
        import socket
        import tempfile
        import threading

        with tempfile.TemporaryDirectory(prefix="mf-sock-test-", dir="/tmp") as tmp:
            sock_path = Path(tmp) / "agent.sock"
            srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            srv.bind(str(sock_path))
            srv.listen(1)

            def serve_once():
                conn, _ = srv.accept()
                with conn:
                    r = conn.makefile("r", encoding="utf-8")
                    line = r.readline()
                    req = json.loads(line)
                    resp = {"state": "ready", "current": True, "revision": "s1", "echo": req["method"]}
                    conn.sendall((json.dumps(resp) + "\n").encode("utf-8"))

            t = threading.Thread(target=serve_once, daemon=True)
            t.start()
            try:
                client = PublicConnection.from_unix_socket(
                    sock_path,
                    forbidden_tokens=RELAY_FORBIDDEN_WIRE_TOKENS,
                )
                try:
                    reply = client.call({"method": "status"})
                    self.assertEqual(reply["revision"], "s1")
                    self.assertEqual(reply["echo"], "status")
                finally:
                    client.close()
                t.join(timeout=5)
            finally:
                srv.close()


if __name__ == "__main__":
    unittest.main()
