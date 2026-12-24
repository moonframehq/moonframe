"""Scheduler v1 MCP schema source. Use 'embedded' to regenerate the Rust catalog."""

import json
import sys


def obj(**fields):
    """Use a trailing underscore for an optional property."""
    return {
        "type": "object",
        "properties": {k.removesuffix("_"): v for k, v in fields.items()},
        "required": [k for k in fields if not k.endswith("_")],
        "additionalProperties": False,
    }


def string(limit):
    return {"type": "string", "minLength": 1, "maxLength": limit}


def choices(*values):
    return {"type": "string", "enum": list(values)}


def integer(low, high):
    return {"type": "integer", "minimum": low, "maximum": high}


def array(item, high=100, low=0):
    return {"type": "array", "items": item, "minItems": low, "maxItems": high}


def union(*variants):
    return {"type": "object", "oneOf": list(variants)}


def tagged(name, **fields):
    return obj(kind=choices(name), **fields)


ID = {**string(128), "pattern": "^[A-Za-z0-9_-]+$"}
TIME = {**string(40), "format": "date-time", "pattern": "Z$"}
CURSOR = string(512)
REV = integer(1, 2**53 - 1)
BOOL = {"type": "boolean"}
TEXT = string(512)
NAME = string(128)
DATA = {"type": "object"}
PAGE = dict(cursor_=CURSOR, limit_=integer(1, 100))
TARGET = dict(job_id=ID, if_revision=REV)
WRITE = dict(request_id=ID)
FILTER = choices("changed", "success", "failure")
MODE = choices("once", "repeat")
DAY = choices("mon", "tue", "wed", "thu", "fri", "sat", "sun")
TRIGGER = union(
    tagged("at", at=TIME),
    tagged("every", seconds=integer(60, 2592000)),
    tagged("calendar", days={"oneOf": [choices("daily"), {**array(DAY, 7, 1), "uniqueItems": True}]},
           time={"type": "string", "pattern": "^([01][0-9]|2[0-3]):[0-5][0-9]$"}, zone=NAME),
    tagged("manual"),
)
ACTION = obj(id=NAME, version=REV, input=DATA)
LIMITS = obj(turns={"type": "integer", "const": 1}, wall_seconds=integer(1, 3600))
DEST = dict(target=ID, when=FILTER)
TTL = {**string(8), "pattern": "^[1-9][0-9]{0,5}[mhd]$"}
DELIVERY = union(
    tagged("notify", when=FILTER),
    tagged("chat", **DEST),
    tagged("publish", **DEST),
    tagged("wake_conversation", **DEST, mode=MODE, instruction=string(4096),
           expires_in=TTL, limits=LIMITS),
)
PLAN = obj(title=NAME, trigger=TRIGGER, action=ACTION, delivery=DELIVERY,
           baseline_=choices("from_activation", "include_existing"), missed_=choices("latest", "skip"))
JOB_STATE = choices("active", "paused", "attention", "disarmed", "expired", "deleted")
JOB = dict(job_id=ID, revision=REV)
SUMMARY = obj(**JOB, title=NAME, state=JOB_STATE, next_at_=TIME)
REVIEW = obj(review_id=ID, status=choices("pending", "approved", "declined", "expired", "stale"),
             operation=choices("create", "edit", "pause", "resume", "run_now", "delete"),
             expires_at=TIME, plan_=PLAN, job_id_=ID, revision_=REV, run_id_=ID,
             permissions=array(TEXT), warnings=array(TEXT), similar=array(ID), next_times=array(TIME, 3))
RUN = obj(**JOB, run_id=ID, due_at=TIME, finished_at_=TIME,
          state=choices("queued", "running", "changed", "unchanged", "failed", "canceled", "unknown"),
          delivery_ids=array(ID), summary_=TEXT)
TOPIC = choices("job.updated", "run.finished", "review.updated", "delivery.updated", "action.changed")
EVENT = obj(event_id=ID, sequence=REV, topic=TOPIC, time=TIME, job_id_=ID, revision_=REV,
            run_id_=ID, review_id_=ID, delivery_id_=ID, summary_=TEXT)
STATE = choices("pending", "claimed", "accepted", "authorized", "started", "completed", "failed",
                "blocked", "expired", "canceled", "unknown")
PUBLIC_ITEM = obj(delivery_id=ID, state=STATE, deadline=TIME, reason_=TEXT)
ITEM = obj(delivery_id=ID, **JOB, event_id=ID, run_id=ID, binding_id=ID, state=STATE,
           deadline=TIME, turn_id_=ID, reason_=TEXT)
ERROR = obj(code=choices("invalid", "denied", "not_found", "conflict", "unsupported", "offline",
                         "expired", "cursor_gap", "rate_limited", "busy", "stale_lease",
                         "invalid_transition", "request_reused", "unknown"),
            message=TEXT, retryable=BOOL, retry_after_seconds_=integer(1, 86400), snapshot_cursor_=CURSOR)
CATALOG = {"agent": [], "receiver": []}


def tool(name, description, args, result, role="agent"):
    CATALOG[role].append({
        "name": name, "description": description, "inputSchema": args,
        "outputSchema": union(obj(ok={"const": True}, data=result), obj(ok={"const": False}, error=ERROR)),
    })


def page(item):
    return obj(items=array(item), next_cursor_=CURSOR)


def receiver(name, description, args, result):
    tool("receiver_" + name, description, args, result, "receiver")


tool("schedule_actions", "Discover scoped actions and delivery targets.", obj(**PAGE),
     obj(items=array(obj(id=NAME, version=REV, input_schema=DATA, permissions=array(TEXT),
                         background=BOOL, supports_change=BOOL)), next_cursor_=CURSOR,
         targets=array(obj(target=ID, label=NAME, modes=array(choices("chat", "publish", "wake_conversation")),
                           background=BOOL)), subscription_id=ID, api_version=choices("1")))
tool("schedule_propose", "Review a new schedule or a complete replacement. Does not activate.",
     obj(**WRITE, plan=PLAN, replace_=obj(**TARGET)), REVIEW)
tool("schedule_watch", "Review a change-triggered conversation wake. Does not activate.",
     obj(**WRITE, title=NAME, action=ACTION, interval_seconds=integer(60, 2592000),
         mode=MODE, target=ID, expires_in=TTL,
         instruction=string(4096), limits=LIMITS), REVIEW)
tool("schedule_review", "Read the outcome of an existing review.", obj(review_id=ID), REVIEW)
tool("schedule_list", "List visible schedules.", obj(**PAGE, state_=JOB_STATE), page(SUMMARY))
tool("schedule_get", "Read a visible schedule.", obj(job_id=ID), obj(job=SUMMARY, plan=PLAN))
tool("schedule_runs", "Read check outcomes separately from delivery status.",
     obj(job_id=ID, **PAGE), page(obj(run=RUN, deliveries=array(PUBLIC_ITEM))))
for operation in ("delete", "pause", "resume", "run_now"):
    tool("schedule_" + operation, f"Request review of {operation} on one revision.",
         obj(**WRITE, **TARGET), REVIEW)
tool("schedule_events", "Read changes since a cursor. Does not take custody.",
     obj(subscription_id=ID, **PAGE), obj(items=array(EVENT), cursor=CURSOR, more=BOOL))

receiver("register", "Reconnect a paired installation or register its stable receiver.",
         obj(**WRITE, installation_id=ID, modes=array(choices("publish", "chat", "wake_conversation"), 3, 1),
             background=BOOL), obj(receiver_id=ID, subscription_id=ID, api_version=choices("1")))
receiver("bind", "Associate an opaque local handle with this receiver.",
         obj(**WRITE, receiver_id=ID, handle=ID, generation=REV, label=NAME), obj(binding_id=ID))
receiver("revoke", "Invalidate a binding and cancel unstarted deliveries.",
         obj(**WRITE, receiver_id=ID, binding_id=ID), obj(revoked=BOOL))
receiver("pending", "Recover outstanding work independently of the event cursor.",
         obj(receiver_id=ID, **PAGE), page(ITEM))
KEY = dict(**WRITE, receiver_id=ID, delivery_id=ID)
LEASE = dict(**KEY, lease_id=ID)
receiver("claim", "Acquire a short exclusive lease on an unstarted delivery.",
         obj(**KEY), obj(item=ITEM, lease_id=ID, lease_until=TIME))
receiver("accept", "Confirm local durable custody. Does not authorize execution.", obj(**LEASE), ITEM)
receiver("authorize", "Fence dispatch and reserve budget immediately before use.",
         obj(**LEASE, binding_id=ID, if_revision=REV),
         obj(dispatch_id=ID, start_by=TIME, delivery=DELIVERY, result=DATA))
receiver("status", "Reconcile a delivery, including after an ambiguous authorization.",
         obj(receiver_id=ID, delivery_id=ID), obj(item=ITEM, dispatch_id_=ID, start_by_=TIME))
DISPATCH = dict(**KEY, dispatch_id=ID)
receiver("receipt", "Persist a correlated start, terminal result or pre-dispatch refusal.",
         union(obj(**DISPATCH, state=choices("started", "completed"), turn_id=ID),
               obj(**DISPATCH, state=choices("completed"), publication_id=ID),
               obj(**DISPATCH, state=choices("failed", "unknown", "canceled"), turn_id_=ID, reason=TEXT),
               obj(**LEASE, state=choices("blocked", "canceled"), reason=TEXT)), ITEM)

CATALOG["receiver"].extend(t for t in CATALOG["agent"] if t["name"] == "schedule_events")

if __name__ == "__main__":
    role = sys.argv[1]
    if role == "embedded":
        tools = {t["name"]: t for entries in CATALOG.values() for t in entries}
        lines = [json.dumps(t, separators=(",", ":")) for _, t in sorted(tools.items())]
        print("[\n" + ",\n".join(lines) + "\n]")
    else:
        print(json.dumps({"tools": sorted(CATALOG[role], key=lambda t: t["name"])}, indent=2))
