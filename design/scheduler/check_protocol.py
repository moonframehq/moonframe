"""Validate the embedded catalogs and the wire examples in both plans."""

import json
import re
from pathlib import Path

from jsonschema import Draft202012Validator as Validator
from protocol import CATALOG, DELIVERY, PLAN

PLANS = Path(__file__).resolve().parents[2] / "plans"
SPEC = (PLANS / "scheduler-protocol.md").read_text()
ARCH = (PLANS / "scheduler.md").read_text()


def validate(schema, value):
    Validator(schema, format_checker=Validator.FORMAT_CHECKER).validate(value)


def reject(schema, value):
    assert not Validator(schema, format_checker=Validator.FORMAT_CHECKER).is_valid(value), value


catalogs = {}
for role, tools in CATALOG.items():
    catalogs[role] = {}
    for tool in tools:
        name = tool["name"]
        assert name not in catalogs[role]
        catalogs[role][name] = tool
        for key in ("inputSchema", "outputSchema"):
            schema = tool[key]
            assert schema["type"] == "object"
            Validator.check_schema(schema)
        validate(tool["outputSchema"], {"ok": False, "error": {
            "code": "denied", "message": "Grant required.", "retryable": False,
        }})
assert catalogs["agent"].keys() & catalogs["receiver"].keys() == {"schedule_events"}
embedded = json.loads((PLANS.parent / "crates/moonframe-scheduler/catalog.json").read_text())
assert {t["name"]: t for t in embedded} == catalogs["agent"] | catalogs["receiver"]
assert len(embedded) == len({t["name"] for t in embedded})
assert not any(n.startswith("receiver_") or "approve" in n for n in catalogs["agent"])

requests = {}
args = {}
frames = 0
for block in re.findall(r"```jsonl\n(.*?)\n```", SPEC, re.S):
    for line in block.splitlines():
        frame = json.loads(line)
        frames += 1
        assert frame["jsonrpc"] == "2.0"
        if frame.get("method") == "tools/call":
            params = frame["params"]
            name = params["name"]
            role = "receiver" if name.startswith("receiver_") else "agent"
            tool = catalogs[role][name]
            validate(tool["inputSchema"], params["arguments"])
            assert frame["id"] not in requests
            requests[frame["id"]] = tool
            args[frame["id"]] = params["arguments"]
        elif "structuredContent" in frame.get("result", {}):
            reply = frame["result"]
            data = reply["structuredContent"]
            assert json.loads(reply["content"][0]["text"]) == data
            assert reply["isError"] == (not data["ok"])
            validate(requests[frame["id"]]["outputSchema"], data)

replies = {}
for number, payload in re.findall(r"result for request (\d+):\n\n```json\n(.*?)\n```", SPEC, re.S):
    data = json.loads(payload)
    validate(requests[int(number)]["outputSchema"], data)
    replies[int(number)] = data["data"]
assert len(replies) == len(re.findall(r"^```json$", SPEC, re.M))
assert replies[4]["job_id"] == replies[11]["items"][0]["job_id"]
assert replies[11]["items"][0]["delivery_id"] == args[23]["delivery_id"]
assert replies[25]["dispatch_id"] == args[26]["dispatch_id"] == args[27]["dispatch_id"]
assert args[26]["turn_id"] == args[27]["turn_id"]
assert args[3]["instruction"] == replies[25]["delivery"]["instruction"]

wake, plan = [json.loads(s) for s in re.findall(r"```json\n(.*?)\n```", ARCH, re.S)]
validate(DELIVERY, wake)
validate(PLAN, plan)
validate(catalogs["agent"]["schedule_propose"]["inputSchema"], {"request_id": "r", "plan": plan})
reject(PLAN, {**plan, "trigger": {**plan["trigger"], "time": "27:30"}})
reject(DELIVERY, {**wake, "limits": {"turns": 2, "wall_seconds": 30}})
reject(requests[3]["inputSchema"], {**args[3], "approved": True})
reject(requests[3]["inputSchema"], {**args[3], "callback_url": "https://example.com/"})
reject(requests[3]["inputSchema"], {**args[3], "interval_seconds": 0})
reject(requests[25]["inputSchema"], {k: v for k, v in args[25].items() if k != "lease_id"})
reject(requests[27]["inputSchema"], {k: v for k, v in args[27].items() if k != "turn_id"})
reject(requests[27]["inputSchema"], {**args[27], "state": "approved"})
print(f"Validated both catalogs, {frames} frames, {len(replies)} structured replies and rejection cases.")
