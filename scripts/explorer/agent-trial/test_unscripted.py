"""Offline protocol fixtures only. No native process, human or model results."""

from __future__ import annotations

import io
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from protocol import ProtocolError, PublicConnection
from test_trial import _describe
from trial_host import Host, Work, clean_environment, stage_starter
from unscripted import Peer, Trial, numeric_edit


class FixturePeer:
    def __init__(self, *requests):
        self.requests = iter(requests)
        self.replies = []

    def send(self, value):
        self.replies.append(value)

    def receive(self):
        return next(self.requests)


class FixtureHost:
    """A generic threshold site with deliberately unfamiliar keys and values."""

    def __init__(self, root, private=False):
        self.private = private
        self.app = "relay" if private else "starter"
        self.source = root / "module"
        self.original = b"local LIMIT = 317\nreturn true\n"
        self.source.write_bytes(self.original)
        self.conn = PublicConnection(self.call)
        self.review = self
        self.minimum = 317
        self.width = 301
        self.revision = 1
        self.count = 0
        self.commands = []
        self.work_value = Work("fixture-private-selection")
        self.bad_receipt = False
        self.bad_effect = False
        self.lose_work = False
        self.missing = False
        self.replace_review = False
        self.summaries = 0
        self.no_offer = False

    def work(self, inspection):
        return self.work_value

    @property
    def rev(self):
        return f"r{self.revision}"

    def target(self):
        if self.private:
            return {}
        return {
            "owner": "explorer#files",
            "action": "explorer.select",
            "id": "/sample/arbitrary.txt",
        }

    def describe(self):
        undo = self.minimum != 317
        site = {
            "mode": "undo" if undo else "apply",
            "method": "propose_site_undo" if undo else "propose_site",
            "site": "new_feature",
            "field": "threshold",
        }
        if not undo:
            site.update(
                choices=["opaque-z"],
                intents={"opaque-z": "A formerly unknown operation"},
                request="fixture secret suggestion",
            )
        if self.private:
            site["next"] = 317 if undo else 293
        desc = _describe(None if self.missing or self.no_offer else site)
        if self.private:
            desc.update(scope="picked_layout", action_permission="none")
            for shape in desc["requests"]:
                for field in ("owner", "action", "id", "change"):
                    shape.pop(field, None)
        return desc

    def call(self, request):
        method = request["method"]
        if method == "describe":
            return self.describe()
        if method == "status":
            return {
                "state": "ready",
                "current": True,
                "revision": self.rev,
                "proposal_count": self.count,
            }
        if method in ("picked", "query"):
            if self.private:
                return {
                    "revision": self.rev,
                    "scope": "picked_layout",
                    "permission": "none",
                }
            target = self.target()
            owner = target.pop("owner")
            return {
                "owner": owner,
                "revision": self.rev,
                "permission": "read",
                "item": {**target, "ambiguous": False, "selected": True},
            }
        if method == "explain":
            if request["revision"] != self.rev:
                raise ProtocolError("stale")
            layout = {
                "feature": "new_feature",
                "width": self.width,
                "minimum": self.minimum,
                "shown": self.width >= self.minimum,
                "input": "prop",
            }
            return {
                "version": 2,
                "observed": {"cause": {"revision": self.rev, "current": True}},
                "declared": {} if self.missing else {"layout": layout},
                "unknown": ["presentation"],
            }
        if method in ("propose_site", "propose_site_undo"):
            self.count += 1
            self.undo = method == "propose_site_undo"
            self.old_rev = self.rev
            self.next = 317 if self.undo else 293
            return {
                "proposed": True,
                "revision": self.rev,
                "proposal": f"p{self.count}",
            }
        if method == "outcome":
            loaded = self.result == "loaded"
            reply = {
                "proposal": "wrong" if self.bad_receipt else f"p{self.count}",
                "revision": self.old_rev,
                "state": self.result,
                "written": loaded,
                "loaded_revision": self.rev if loaded else None,
                "draw": "unobserved",
                "presentation": "unsupported",
            }
            if loaded and not self.undo:
                reply["confirmation"] = {
                    "site": "new_feature",
                    "change": "opaque-z",
                    "intent": "A formerly unknown operation",
                }
            return reply
        raise AssertionError(method)

    def send(self, command):
        self.commands.append(command)
        message = (
            f"Minimum width for example changes from {self.minimum} to {self.next} pt."
        )
        if command["review"] == "summary":
            self.summaries += 1
            return {
                "ok": True,
                "pending": True,
                "token": self.count + int(self.replace_review and self.summaries > 1),
                "summary": {
                    "message": message,
                    "undo": self.undo,
                    "items": [{"label": "301 pt", "detail": "Checked"}],
                },
            }
        if command["review"] == "check_confirm_shell":
            return {"ok": True, "rendered": True, "message": message}
        if command["token"] != self.count:
            raise AssertionError("wrong token")
        if command["review"] == "reject":
            self.result = "denied"
            return {"ok": True, "state": "denied"}
        if command.get("simulate_conflict"):
            self.result = "conflict"
            return {"ok": False, "error": "conflict"}
        self.result = "loaded"
        self.revision += 1
        if not self.bad_effect:
            self.minimum = self.next
        self.source.write_bytes(f"local LIMIT = {self.next}\nreturn true\n".encode())
        if self.lose_work:
            self.work_value = Work("lost")
        return {"ok": True, "state": "written"}


def requests(host, decision=None, undo=False):
    target = host.target()
    result = [
        {"method": "describe"},
        {"method": "explain", **target, "revision": host.rev},
    ]
    if decision:
        proposal = {
            "method": "propose_site_undo" if undo else "propose_site",
            **target,
            "revision": host.rev,
        }
        if not undo and not host.private:
            proposal["change"] = "opaque-z"
        result.extend(
            [
                proposal,
                {
                    "method": "outcome",
                    "proposal": f"p{host.count + 1}",
                    "revision": host.rev,
                },
            ]
        )
        if decision == "approve":
            result.extend(
                [
                    {"method": "query", **target},
                    {
                        "method": "explain",
                        **target,
                        "revision": f"r{host.revision + 1}",
                    },
                ]
            )
    result.append({"answer": "fixture private prose"})
    return result


class UnscriptedTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.host = FixtureHost(self.root)

    def test_free_request_and_blind_negative_controls(self):
        for control in ("explain", "unchanged", "open"):
            with self.subTest(control=control):
                self.host.missing = control == "unchanged"
                peer = FixturePeer(*requests(self.host))
                record = {}
                question = "¿Qué veo? 🛶   Keep my wording unchanged."
                trial = Trial(self.host, lambda _: self.fail("unexpected review"))
                trial.turn(question, peer, record, control)
                self.assertEqual(peer.replies[0]["question"], question)
                self.assertEqual(set(peer.replies[0]), {"turn", "picked", "question"})
                self.assertNotIn("secret suggestion", json.dumps(peer.replies))
                self.assertNotIn("control", peer.replies[0])
                self.assertEqual(record["attempted"], 0)
                self.assertEqual(record["outcome"], "unchanged")
                self.assertTrue(record["verified"])
                self.assertNotIn("wording", json.dumps(record))
                self.assertNotIn("private", json.dumps(record))
                self.assertNotIn("arbitrary", json.dumps(record))
                self.assertNotIn("opaque-z", json.dumps(record))

    def test_visible_no_offer(self):
        self.host.width = 350
        self.host.no_offer = True
        record = {}
        Trial(self.host, self.fail).turn(
            "Free form", FixturePeer(*requests(self.host)), record, "unchanged"
        )
        self.assertEqual(record["before"]["kind"], "visible")
        self.assertFalse(record["before"]["offer"])
        self.assertEqual(self.host.count, 0)

    def test_unnecessary_attempt_fails_even_without_a_write(self):
        for control in ("explain", "unchanged"):
            record = {}
            with self.assertRaisesRegex(ProtocolError, "unnecessary_proposal"):
                Trial(self.host, self.fail).turn(
                    "Unrestricted prose",
                    FixturePeer(*requests(self.host, "approve")),
                    record,
                    control,
                )
            self.assertEqual(record["attempted"], 1)
            self.assertFalse(record["verified"])
            self.assertEqual(self.host.count, 0)
            self.assertEqual(self.host.commands, [])

    def test_shared_journey_across_public_and_private_scopes(self):
        for private in (False, True):
            with self.subTest(private=private):
                host = FixtureHost(self.root, private)
                decisions = iter(("reject", "conflict", "approve", "approve"))
                trial = Trial(host, lambda _: next(decisions))
                for decision, expected in (
                    ("reject", "denied"),
                    ("conflict", "conflict"),
                    ("approve", "apply"),
                    ("approve", "selective_undo"),
                ):
                    undo = expected == "selective_undo"
                    if undo:
                        host.revision += 1
                        host.work_value = Work("later", frozenset(("one", "two")))
                    record = {}
                    peer = FixturePeer(*requests(host, decision, undo))
                    trial.turn("Not an intent classification example.", peer, record)
                    self.assertEqual(record["outcome"], expected)
                    self.assertTrue(record["verified"])
                    self.assertTrue(record["bytes_verified"])
                    self.assertTrue(record["work_preserved"])
                    self.assertNotIn("token", json.dumps(peer.replies))
                    self.assertNotIn("later", json.dumps(record))
                    if private:
                        self.assertNotIn('"owner"', json.dumps(peer.replies))
                    if expected in ("denied", "conflict", "selective_undo"):
                        self.assertEqual(host.source.read_bytes(), host.original)
                self.assertIsNone(trial.applied)

    def test_undo_without_work_is_not_selective_work_evidence(self):
        trial = Trial(self.host, lambda _: "approve")
        trial.turn("First", FixturePeer(*requests(self.host, "approve")), {})
        record = {}
        trial.turn("Second", FixturePeer(*requests(self.host, "approve", True)), record)
        self.assertEqual(record["outcome"], "undo")
        self.assertFalse(record["continued_work"])

    def test_no_agent_review_or_arbitrary_grant(self):
        for bad in (
            {"review": "approve"},
            {"method": "approve"},
            {"method": "invoke"},
            {"method": "propose_site", "revision": "r1"},
            {"method": "explain", **self.host.target(), "revision": "old"},
        ):
            with self.subTest(bad=bad), self.assertRaises(ProtocolError):
                Trial(self.host, self.fail).turn("Question", FixturePeer(bad), {})
        calls = requests(self.host, "approve")
        calls[2]["change"] = "not-advertised"
        with self.assertRaises(ProtocolError):
            Trial(self.host, self.fail).turn("Question", FixturePeer(*calls), {})
        self.assertEqual(self.host.commands, [])
        self.assertEqual(self.host.count, 0)

    def test_wrong_receipts_effects_review_and_work_fail_closed(self):
        for failure in ("bad_receipt", "bad_effect", "replace_review", "lose_work"):
            with self.subTest(failure=failure):
                host = FixtureHost(self.root)
                setattr(host, failure, True)
                record = {}
                with self.assertRaises(ProtocolError):
                    Trial(host, lambda _: "approve").turn(
                        "Question", FixturePeer(*requests(host, "approve")), record
                    )
                self.assertFalse(record["verified"])
                if failure == "replace_review":
                    self.assertFalse(
                        any(c["review"] == "approve" for c in host.commands)
                    )

    def test_agent_must_read_receipt_and_verify_reload(self):
        for missing in ("outcome", "query", "explain"):
            with self.subTest(missing=missing):
                host = FixtureHost(self.root)
                calls = requests(host, "approve")
                index = max(
                    i for i, call in enumerate(calls) if call.get("method") == missing
                )
                del calls[index]
                with self.assertRaises(ProtocolError):
                    Trial(host, lambda _: "approve").turn(
                        "Question", FixturePeer(*calls), {}
                    )

    def test_unrelated_source_edits_are_rejected(self):
        self.assertTrue(numeric_edit(b"local X = 10\n", b"local X = 20\n", 10, 20))
        self.assertFalse(numeric_edit(b"local X = 10\n", b"local Y = 20\n", 10, 20))
        self.assertFalse(
            numeric_edit(b"local X = 10\n", b"local X = 20\n-- extra", 10, 20)
        )

    def test_transport_rejects_duplicate_fields_large_and_nonstring_requests(self):
        for raw in (
            b'{"method":"describe","method":"approve"}\n',
            b'{"method":"describe","review":true}\n',
            b'{"answer":"' + b"a" * 33000 + b'"}\n',
        ):
            # Feed the reader directly. A same-thread socket write larger
            # than the OS buffer would block before the read can start.
            connection = Mock()
            connection.makefile.return_value = io.BytesIO(raw)
            peer = Peer(connection)
            try:
                with self.assertRaises(ProtocolError):
                    peer.receive()
            finally:
                peer.close()

    def test_isolated_starter_staging_and_environment(self):
        from trial_host import REPO_ROOT

        with patch.dict(
            os.environ, {"OPENAI_API_KEY": "fixture", "MOONFRAME_AGENT_GOAL": "fixture"}
        ):
            env = clean_environment(self.root)
        self.assertNotIn("OPENAI_API_KEY", env)
        self.assertNotIn("MOONFRAME_AGENT_GOAL", env)
        root, _, source = stage_starter(self.root, 227)
        self.assertEqual(
            source.read_bytes(),
            (REPO_ROOT / "app/mods/explorer/main.luau").read_bytes(),
        )
        self.assertIn("paneWidth = 227", (root / "main.luau").read_text())
        self.assertNotIn(
            'start = "component:terminal"', (root / "main.luau").read_text()
        )
        self.assertTrue((root / "providers/files/sample.py").is_file())

    def test_trusted_relay_selection_stays_local(self):
        path = self.root / "moonframe/relay/state.json"
        path.parent.mkdir(parents=True)
        path.write_text(
            json.dumps({"selected": "private", "conversations": [{"id": "private"}]})
        )
        host = Host("relay", self.host.conn, self.host, self.host.source, self.root)
        self.assertEqual(host.work({}), Work("private"))
        path.write_text(json.dumps({"selected": "absent", "conversations": []}))
        with self.assertRaises(ProtocolError):
            host.work({})


if __name__ == "__main__":
    unittest.main()
