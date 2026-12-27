# Scheduler MCP and callback protocol v1

Target contract. See [the daemon guide](../docs/scheduler.md) for current implementation limits. The [architecture](scheduler.md) covers installation,
execution and UI. This document defines the v1 wire contract. The daemon
embeds [the MCP catalog](../crates/moonframe-scheduler/catalog.json) and
filters `tools/list` by the caller's role. The catalog defines the JSON
Schema 2020-12 input and output objects. Check the schemas and examples
from the repository root with the following command.

```sh
cargo test --locked -p moonframe-scheduler protocol::tests
```

## Connection and trust

One per-user service owns the database. A stdio client launches
`moonframe-schedulerd mcp` as a forwarding process. A native client connects
to the private socket directly. Both use the same MCP JSON-RPC frames and
handlers after local authentication. UTF-8, one JSON object per LF, no
batch, maximum 1 MiB per frame including the LF. Keep diagnostics on stderr.
No remote listener in v1. Disconnect tears down transient subscriptions
and outstanding reads. A committed proposal, job, watch or delivery survives.

Target MCP `2025-11-25` for v1. Follow the pinned
[lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle),
[stdio framing](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports),
[tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)
and [resources](https://modelcontextprotocol.io/specification/2025-11-25/server/resources)
specifications. Scheduler version 1 is independent of MCP's date. Request
IDs below are examples. The first two frames are a request and response,
then the client signals readiness.

```jsonl
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"simple","version":"1"}}}
{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{"listChanged":false},"resources":{"subscribe":true,"listChanged":true}},"serverInfo":{"name":"moonframe-scheduler","version":"1.0.0"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
```

Negotiate before normal calls. Disconnect if incompatible. Check
`api_version` in discovery or registration before mutating state. Unknown
major versions fail closed. Adding an optional feature requires discovery
or a separately versioned tool. Preserve existing v1 payloads.

- **Agent session.** A trusted host broker hands the bridge an inherited,
  short-lived connection bound to app, profile, principal, conversation
  and scope. A standalone client pairs through local user review and a
  protected credential store. Never take identity from clientInfo, argv,
  action inputs or a claimed receiver ID. Without trusted pairing, fail
  closed. A shared gateway must preserve the per-chat binding or omit
  `current` and wake capabilities. Never infer a chat from the focused tab.
- **Receiver session.** A separate grant bound to the installed host is
  required for the receiver catalog. Never expose that connection to a
  model, generated window or generic tool gateway. Receiver credentials
  stay outside the tool payload. An ID only identifies a record.
- **User review.** Only the trusted local review surface can approve or
  decline. Its private channel consumes a single-use review challenge
  bound to principal, canonical plan, revision, grants, expiry and target.
  No MCP approval operation. If no review surface exists, return
  `unsupported`. All stateful decisions live in the daemon.
- Apply grants to every list, read, dispatch, result and replay. Hide
  foreign IDs as `not_found`. Never share a cursor between grants. An
  explicit read-only cross-app grant omits private arguments, instructions
  and binding metadata. Omit `schedule_get` for summaries-only sessions
  and deny detail reads on individual summaries-only jobs. On revocation
  stop streaming, invalidate cursors and prevent new dispatch.

## Calls and outcomes

Each catalog entry is a standard `tools/call`. Reply with
`structuredContent` and the same JSON serialized into one text block for
older clients. The schemas in the catalogs describe structuredContent.
Malformed JSON, invalid envelopes, unknown methods, unknown tools and
invalid tool arguments use JSON-RPC errors (-32700, -32600, -32601,
-32602 for either of the last two). A valid operation rejected by policy
or state returns a tool result with `isError:true`. Example:

```jsonl
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"schedule_pause","arguments":{"request_id":"req_2","job_id":"j7","if_revision":2}}}
{"jsonrpc":"2.0","id":2,"result":{"isError":true,"structuredContent":{"ok":false,"error":{"code":"conflict","message":"Read the current revision.","retryable":false}},"content":[{"type":"text","text":"{\"ok\":false,\"error\":{\"code\":\"conflict\",\"message\":\"Read the current revision.\",\"retryable\":false}}"}]}}
```

- Opaque IDs are strings. Timestamps are UTC RFC 3339 ending in Z.
  Calendar zones are IANA names. Sequences start at 1. All integers fit
  the safe JSON integer range. JSON keys must be unique. Reject undeclared
  fields. Validate action inputs and results against the reviewed registry
  schema and restrict them to 32 KiB each. Return at most 20 rows by
  default, 100 requested, cutting pages earlier to respect serialized size.
- For mutations, persist the request ID, normalized arguments and outcome
  atomically, scoped to principal, grant and tool. Replay the same request
  after transport failure with a fresh JSON-RPC ID. Different arguments
  for the same key yield `request_reused`. Recheck grants on replay. Never
  return fresh authority from an expired lease or dispatch. Retain keys
  for the life of the operation plus 30 days. After that, reconcile via
  review, job or delivery IDs before acting. Cancellation of a tool call
  cannot undo a commit. Use explicit job controls.
- Back off with jitter on retryable errors, respecting retry_after_seconds.
  Stop at the applicable deadline. For conflicts fetch current state and
  seek fresh review. For unknown effects reconcile before retrying. Rate
  limit by grant. Redact errors and never log prompts, tokens or item data.

## Agent catalog

| Tool | Contract and effect |
| --- | --- |
| `schedule_actions` | Discover action IDs, versions, input schemas, permissions, headless and change support, target handles, delivery modes and event subscription ID. |
| `schedule_propose` | Supply a plan. For full replacement include `replace:{job_id,if_revision}`. Resolve targets and preview the next three times. Return a review. |
| `schedule_watch` | Convenience proposal for an interval check that wakes one bound chat on a meaningful change. Requires change support, expiry and limits. |
| `schedule_review` | Read the same review after the person decides, including job ID and committed revision or manual run ID. |
| `schedule_list`, `schedule_get` | Summary page or one current definition. |
| `schedule_runs` | Newest first, with distinct action outcome and delivery states. |
| `schedule_pause`, `schedule_resume`, `schedule_delete`, `schedule_run_now` | Request review against one revision. Each accepts request_id, job_id and if_revision. |
| `schedule_events` | Page forward through an authorized event stream. Reading never claims or acknowledges work. |

A pending review expires in ten minutes. Similar jobs produce warnings.
Approval uses compare-and-swap on the expected revision. Create starts at
revision 1. Edit, pause, resume and delete increment it. A stale review
cannot overwrite newer intent. Approval of run-now creates a separate
occurrence with the current revision and no change to cadence. Disallow
run-now on paused, disarmed or deleted jobs. Never overlap a running check.
The agent can conclude “scheduled” only after an approved review.

Triggers are one UTC instant, interval anchored at activation, local calendar
or manual. For change actions default to a silent successful baseline from
activation and catch up once after sleep. An action declares what counts as
changed and provides a stable source version. A watch on an already running
CI check takes the pinned check identity and state at approval, immediately
rechecks and treats terminal as a match even if it raced approval. Do not
silently baseline away such a transition. A failed check cannot advance a
cursor. Distinguish the check failing to read CI from CI reporting failure.

`schedule_watch` expands to an every trigger, from_activation, latest and
a wake_conversation delivery with when=changed. Mode once disarms at first
match, repeat re-arms until expiry. The expiry is measured from activation
in elapsed minutes, hours or days, at most 30 days. A recurring schedule may
also use `schedule_propose` with a wake on success or failure. Success
includes unchanged. A wake on changed requires a change-aware action.
Use once with an at trigger. The effective cap is the stricter of reviewed
and host limits. Default maximum 10 wakes per binding per UTC day and a
60-second cooldown. A wake can spend one turn. Show caps before approval.

### Example from a Sheprd chat

The host already paired receiver r1 and bound the current chat to b4.
These example frames omit unrelated exchanges. The agent can end its turn
after proposing. User approval is asynchronous. No open tool call is needed.

```jsonl
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"schedule_watch","arguments":{"request_id":"watch_19","title":"Explain CI result","action":{"id":"sheprd.ci_terminal","version":1,"input":{"check":"check_88"}},"interval_seconds":300,"target":"current","mode":"once","expires_in":"24h","instruction":"Explain the CI result and identify the first failure, if any.","limits":{"turns":1,"wall_seconds":180}}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"schedule_review","arguments":{"review_id":"review_9"}}}
```

An approved structured result for request 4:

```json
{"ok":true,"data":{"review_id":"review_9","status":"approved","operation":"create","expires_at":"2026-12-24T17:10:00Z","job_id":"j7","revision":1,"permissions":["Read check_88","Wake conversation b4 once"],"warnings":[],"similar":[],"next_times":["2026-12-24T17:05:00Z"]}}
```

## Events, resources and replay

Expose only granted `schedule://jobs/{id}` and
`schedule://subscriptions/{id}/events` through resources/list and
resources/read. Return application/json text containing the job detail
or a stream descriptor with subscription_id and latest sequence (0 if
empty). Use resources/subscribe and resources/unsubscribe for this
connection. Signal changed URIs with notifications/resources/updated.
Send list-changed notifications when the visible inventory changes.
Coalesce hints for slow readers. Disconnect overfull streams and allow
replay. Never buffer an unbounded queue on the UI thread.

A durable subscription is provisioned with the agent grant or receiver,
independent of MCP's live subscription. Each has an ordered, gap-free
sequence for committed, authorized events. Order is local to that stream.
The same event can appear in multiple streams. A delivery ID identifies
one intended effect. A run can produce zero or more deliveries.

```jsonl
{"jsonrpc":"2.0","id":10,"method":"resources/subscribe","params":{"uri":"schedule://subscriptions/s1/events"}}
{"jsonrpc":"2.0","id":10,"result":{}}
{"jsonrpc":"2.0","method":"notifications/resources/updated","params":{"uri":"schedule://subscriptions/s1/events"}}
{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"schedule_events","arguments":{"subscription_id":"s1","cursor":"c16"}}}
```

Structured result for request 11:

```json
{"ok":true,"data":{"items":[{"event_id":"e17","sequence":17,"topic":"action.changed","time":"2026-12-24T17:05:00Z","job_id":"j7","revision":1,"run_id":"run5","delivery_id":"d17","summary":"CI finished with a failure"}],"cursor":"c17","more":false}}
```

Subscribe first, then drain from the saved cursor. Without a cursor start
at the oldest retained event. Persist processed IDs and the returned cursor
in one local transaction, even on an empty page. Drain while more is true
and again if a hint arrived in flight. Other list calls use snapshot-bound
next_cursor, omitted at end. Cursors are opaque and bound to stream, grant
and query. Keep event metadata 30 days. On cursor_gap return a fresh
snapshot_cursor at the current high-water mark. Subscribe, rebuild current
state including receiver_pending, then resume after that mark. Duplicate
observations are safe. On every reconnect scan pending work even if the
cursor is current. A disconnected host helper can be activated by the OS
through its registered service. Without that capability display “waiting
for app” and retain work until deadline.

Only a reviewed action match creates a wake. Job updates, receipt events,
empty runs and replay cannot trigger it. Include job and revision for job
events, run ID for run events, review ID for review events, and delivery ID
for delivery events. Suppress repeated source versions transactionally with
cursor advancement, occurrence outcome, event, delivery and once-disarm.
Commit first, then signal. No receipt re-arms a once watch.

## Receiver protocol

One authenticated host owns the durable inbox per installation/profile.
Register once per connection using a stable installation ID. Obtain the same
receiver and subscription after restart. Bind an opaque locally persisted
handle and generation to a conversation or app target. Rebinding the same
tuple is idempotent. A changed identity invalidates old bindings and requires
new review. Revoke on deletion or stop. Validate ownership on every call.

| Operation | Transaction |
| --- | --- |
| `receiver_register` | Advertise modes and headless ability. Intersect with paired host permissions. |
| `receiver_bind`, `receiver_revoke` | Issue or retire a binding. A label is for display only. |
| `receiver_pending` | Snapshot all nonterminal deliveries including those already accepted or dispatched. |
| `receiver_claim` | Atomically lease one eligible delivery to one consumer for 30 seconds. Return metadata, no prompt. |
| `receiver_accept` | After writing a durable inbox row keyed by delivery ID, acknowledge custody using the lease. |
| `receiver_authorize` | Validate lease, exact binding, current revision, grant, deadline and limits. Reserve budget and return a single dispatch ID, start deadline, approved instructions and bounded result. |
| `receiver_receipt` | Record a refusal under the lease or a correlated dispatch outcome. |
| `receiver_status` | Read authoritative state by delivery ID after ambiguity, without minting authority. |

Example receiver requests on a separate host connection. Response IDs
r1, b4, l1 and x1 are illustrative. Lease and dispatch IDs stay private.

```jsonl
{"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":"receiver_register","arguments":{"request_id":"p1","installation_id":"install_a","modes":["wake_conversation"],"background":true}}}
{"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"receiver_bind","arguments":{"request_id":"p2","receiver_id":"r1","handle":"local_8","generation":1,"label":"CI investigation"}}}
{"jsonrpc":"2.0","id":22,"method":"tools/call","params":{"name":"receiver_pending","arguments":{"receiver_id":"r1"}}}
{"jsonrpc":"2.0","id":23,"method":"tools/call","params":{"name":"receiver_claim","arguments":{"request_id":"p3","receiver_id":"r1","delivery_id":"d17"}}}
{"jsonrpc":"2.0","id":24,"method":"tools/call","params":{"name":"receiver_accept","arguments":{"request_id":"p4","receiver_id":"r1","delivery_id":"d17","lease_id":"l1"}}}
{"jsonrpc":"2.0","id":25,"method":"tools/call","params":{"name":"receiver_authorize","arguments":{"request_id":"p5","receiver_id":"r1","delivery_id":"d17","lease_id":"l1","binding_id":"b4","if_revision":1}}}
{"jsonrpc":"2.0","id":26,"method":"tools/call","params":{"name":"receiver_receipt","arguments":{"request_id":"p6","receiver_id":"r1","delivery_id":"d17","dispatch_id":"x1","state":"started","turn_id":"t9"}}}
{"jsonrpc":"2.0","id":27,"method":"tools/call","params":{"name":"receiver_receipt","arguments":{"request_id":"p7","receiver_id":"r1","delivery_id":"d17","dispatch_id":"x1","state":"completed","turn_id":"t9"}}}
{"jsonrpc":"2.0","id":28,"method":"tools/call","params":{"name":"receiver_status","arguments":{"receiver_id":"r1","delivery_id":"d17"}}}
```

Structured result for request 25:

```json
{"ok":true,"data":{"dispatch_id":"x1","start_by":"2026-12-24T17:05:15Z","delivery":{"kind":"wake_conversation","target":"b4","when":"changed","mode":"once","expires_in":"24h","instruction":"Explain the CI result and identify the first failure, if any.","limits":{"turns":1,"wall_seconds":180}},"result":{"check":"check_88","conclusion":"failed","first_failure":"macOS tests"}}}
```

### State transitions and crash boundaries

| From | Condition | To |
| --- | --- | --- |
| pending | Exclusive claim | claimed |
| claimed | Durable acceptance | accepted |
| claimed or accepted | Lease expires before authorization | pending with old lease fenced |
| claimed or accepted | Binding cannot be used or user stopped | blocked or canceled |
| pending, claimed or accepted | Deadline, revoked permission, superseded revision | expired or canceled |
| accepted | Successful authorization | authorized |
| authorized | Matching wake begins | started |
| authorized | Passive publication committed | completed with publication ID |
| started | Matching successful turn ends | completed with same turn ID |
| authorized or started | Confirmed failure, cancellation or ambiguous execution | failed, canceled or unknown |

- A wake waits behind user work. Check eligibility on receipt and just
  before starting in the host's serialized chat queue. If busy before
  authorization, let the lease lapse and retry on idle. Do not spin. Keep
  distinct deliveries for distinct changes in v1. Collapse duplicate
  source versions. A wake that only the clock repeats (`when` is `success`
  or `failure`, and the trigger isn't `manual`) replaces the job's earlier one
  if that is not yet authorized, which is then canceled. Order by sequence per binding and allow at most
  one live dispatch per binding. A stale lease never authorizes work.
- Delivery may start for 24 hours after a match, separately from trigger
  expiry. Authorization consumes the lease permanently and commits the
  dispatch decision. Start within 15 seconds or before delivery deadline,
  whichever is earlier. Persist dispatch ID before sending. Use delivery
  ID as the host queue's unique submission key. Revalidate binding, stop
  state and grants locally. On a new busy race fail without interrupting.
  Pause, delete or edit cancels older unissued work. After authorization
  request cancellation best effort and report actual outcome. An issued
  dispatch may already be running. Once-disarmed jobs still permit their
  captured delivery under the approved revision.
- Lost authorization response: reconcile status, then replay only the
  identical authorization request while valid. No second dispatch.
  Crash after prompt submission: look up the delivery key in the host's
  durable turn ledger. Replay recorded receipts in order, never a blind
  prompt. If the host cannot establish what happened, mark unknown and
  require inspection. Keep unknown as a hold on further wakes for that
  binding until reviewed. No new lease after authorization. Missing start
  evidence after start_by or completion evidence after the wall limit
  plus 60 seconds goes to reconciliation, never automatic re-execution.
  Allow 60 seconds for late start evidence before marking unknown.
- Terminal outcomes are immutable. Identical receipts are idempotent.
  Reject skipped start, wrong turn, stale dispatch or conflicting terminal
  receipt. The receiver durably queues receipts until acknowledged.
  A late receipt after unknown is audit evidence for manual review.
  Expire cached private payloads on terminal outcome. Keep only redacted
  metadata and deduplication keys as required.
- For chat and publish, upsert by delivery ID without invoking an agent.
  Notify uses the daemon's local notification adapter. For wake, pass the
  instruction separately from untrusted result data. Resume the pinned
  session with its existing history. Never paste a transcript or give
  fetched text tool permissions. Require matching prompt and successful
  turn evidence. Idle, socket ACK, an unrelated reply or the next model
  output cannot complete this delivery. Hosts lacking these guarantees
  must omit wake support.

## Acceptance cases before implementation ships

Test two clients against the same service with injected clock and crash
points. Disconnect the proposing agent before approval. Complete the check
while the receiver is offline. Reconnect twice with competing windows.
Expect one captured event, one accepted dispatch and one matching turn.
Inject crashes before and after each durable write, including lost replies.
Verify cursor compaction cannot lose pending work. Verify a wrong grant,
stale lease, expired review, swapped conversation, malicious result text,
busy agent, canceled job, failed check, unrelated completion and midnight
budget rollover. Repeat with a passive Simple result and a real Sheprd
bound turn. Measure idle wakeups with no subscribers and with an idle
subscriber. The schema checks alone do not exercise any of those behaviors.
