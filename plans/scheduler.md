# Moonframe schedules

Architecture and rollout plan. See [the daemon guide](../docs/scheduler.md)
for the implemented subset. The screens remain mockups.

Start with “Check every day for new items” in a Simple chat that has three
feeds open. The user reviews a card once. Tomorrow, two new articles arrive
together in that chat. A quiet day leaves one line in history. The check
uses no model. “Summarize both” spends a turn only when clicked.

See the [v1 MCP and callback protocol](scheduler-protocol.md) for the wire
contract, schemas, recovery rules and example exchanges.

## One scheduler, independent clients

One daemon owns the schedule format, validation, execution clock, MCP server,
callback subscriptions and history. Simple, Sheprd and third-party clients
use the same versioned Schedule, Run and Delivery records. An app may
provide its own UI or none. A schedule survives the editor closing, a tool
disconnecting and the agent that proposed it exiting. Sharing a service
does not grant one app access to another app’s jobs.

Example in Sheprd: “Wake me in this conversation when CI finishes. If it
fails, explain the first failure.” The agent registers a one-shot watch,
then ends its turn. A Sheprd check reports the terminal state. The daemon
queues one callback. Sheprd resumes the bound conversation and supplies the
result with the approved instruction. No polling by a model, open MCP call
or foreground window is required. The trigger can instead be an ordinary
timer, a deadline, or a repeated check that reports a meaningful change.

## What the user sees

1. Resolve “these” to stable IDs from the current reader selection. If only a
   subset is visible, show its exact names. If the source is unclear, ask
   “Which list should I check?” Offer known sources. Never infer access from
   arbitrary text in a web page or a chat window.
2. Suggest daily at 9 AM in the current named zone. Show the next occurrence,
   source, permissions, destination, machine, cap and quiet policy. Let the
   person adjust any of them, including “also include existing items”.
   An explicit Create schedule activates it. Say “draft” until saved. If
   background access needs setup, explain it and offer setup or cancel.
3. Leave a compact schedule link in this chat. Put Schedules under View even
   when empty. Show its activity icon after the first save, with a dot for
   unresolved failures. No extra toolbar control on an empty launcher.
4. Schedules covers this profile across chats. Show next runs, paused jobs,
   problems with a repair action, and service health. Select one for its
   settings and runs. On narrow windows push details with a Back button.
   Run now, Pause, Edit, Stop running job and Delete are distinct. The plus
   opens the same editor without a conversation. Show the next three times.
5. By default a result is a labeled activity entry with links. It does not send a
   prompt, activate the window, interrupt a turn or trigger Auto. Clicking
   a notification opens the matching result. No change is silent by default.
   First persistent failure gets one alert, then a visible unresolved state.
6. For an agent-capable destination, offer **Post result** (default) or
   **Wake this conversation**. Preview the exact app, conversation, condition,
   instruction, expiry, once or recurring behavior and budget. Show whether
   waking works with the app quit. Show “Waiting for change”, “Waiting for
   chat”, “Agent working” or a link to the completed turn. Let the user
   cancel the watch from the conversation. A one-shot watch ends once its
   event is captured, even if delivering it takes longer.

The four screens in `design/scheduler/mockups.luau` use illustrative data.
To reproduce with a capture-enabled Moonframe binary at the repository root:

```sh
tmp=$(mktemp -d)
cp examples/simple/style.luau "$tmp/"
moonframe --user "$tmp" mockup check design/scheduler/mockups.luau
moonframe --user "$tmp" mockup render design/scheduler/mockups.luau --out "$tmp/shots"
```

## Reuse across apps

Keep the Sheprd ideas of a reviewed plan, a local runner, manual runs,
budgets and a run log. Leave repository discovery, worktrees and GitHub
semantics to apps. Start with one typed action per schedule. Keep scheduling,
the action and the delivery destination independently replaceable.

| When | Action | Delivery |
| --- | --- | --- |
| Once on Dec 28 | Reminder | Local notification |
| Every day at 9 | Check selected feeds | New items in a chat |
| Every 6 hours | Compare a fare to a threshold | Notify on crossing |
| Monday at 8 | Summarize saved articles | Weekly briefing |
| Month start | Archive receipts in an approved folder | Receipt in app history |
| On demand | Refresh a cached report | Update an app view |

The last three illustrate extensions. Apps can ship without chat. Add cron
and deduplicated app events later. For “summarize only when new items
arrive”, allow an optional bounded agent step on a changed result before
delivery. Defer arbitrary scripts, workflow graphs and remote runners.

### Boundaries

- **Core Rust library** owns plan validation, next times, occurrence IDs,
  retry and overlap policy. Inject clock, zone data, storage and executors.
  No GPUI, ACP or Simple dependencies.
- **moonframe-schedulerd** is one opt-in local service per signed-in OS
  user. Start with macOS launchd. One versioned protocol, compatible client
  handshake, explicit service status and upgrade ownership across standalone
  bundles. The first approved background job offers registration. Keep the
  binary in a stable user service location. Only a trusted installer updates
  it. Disable and uninstall are available in settings. Avoid downgrades.
  Linux user services follow. Unsupported hosts show background unavailable.
- **Client library** provides authenticated local IPC, typed commands,
  event replay and callback receipts. No Luau or window dependency.
  Native Sheprd can use it directly. Generate MCP tool inputs and native
  client schemas from the same contracts. The daemon owns all policy.
- **Optional Moonframe UI package** provides the reusable Luau editor,
  proposal, history, activity mod and result components. Apps import it
  via `requires` and mount the pieces they need. A small host-compiled
  provider adapts the client library off the UI thread.
  Publish only non-sensitive health and counts in `app.scheduler`. Serve
  private details by scoped replies to trusted owners. Push changes to
  subscribers and page history on demand. No timers in hidden views.
- **Executors** run independently of a window. Prefer Wasm for new package
  actions. Run a pinned component in a bounded worker with only the reviewed
  capabilities. Host-built actions such as the existing native feed engine
  can ship in a versioned headless worker selected by the trusted host.
  An action requiring an open app explicitly says so and can defer until
  reconnect. Never run a path, arbitrary shell string or mod supplied by a
  tool. Jobs belong to an app installation and profile on one host.
- **Simple** wires the guarded shell, chat destinations and activity region.
  Use `examples/simple/components/simple-commands.luau`, the shell's
  `agents` declaration and `simple-chat.luau` brief to expose discovery.
  A generated window or an imported chat cannot approve a job. Shared UIs
  and chat exports never carry an active schedule or credentials.
- **Sheprd adapter** keeps native approval, repo and agent integration.
  Use the common records for new jobs. Keep existing Luau automations on
  their existing runner until equivalent triggers, permissions, budgets
  and receipts are proven. For migration, preview and reapprove each
  mapping, disable its old trigger before enabling the new one, and
  preserve a rollback path. Never run both clocks for the same job.

### MCP lives in the daemon

Expose a server to any authorized MCP client. A proposed
`moonframe-schedulerd mcp` stdio mode forwards a session over private IPC
to the one service. No per-client clock, database, GUI, API key in command
arguments or network listener. The daemon handles initialization, schema
discovery, calls, subscriptions and per-session authorization. Closing
stdio closes that connection only. Follow the MCP
[transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
and [resource subscription](https://modelcontextprotocol.io/specification/2025-11-25/server/resources)
contracts for the negotiated version.

- A trusted app pairs a client with a revocable grant for specific actions,
  jobs and destinations. A standalone tool client can obtain user approval
  via a trusted local review surface independent of Simple. No paired
  destination means no conversation wake option. An explicit shared grant
  can let two apps view the same schedule without duplicating it.
- Expose scoped resources such as `schedule://jobs/{id}` and
  `schedule://subscriptions/{id}/events`. Connected subscribers get
  `notifications/resources/updated` and read from their saved cursor.
  Clients without subscriptions can fetch changes via `schedule_events`.
  A resource update is a hint. A dormant model cannot receive one by itself.
- The callback receiver belongs to the caller's host, independently of any
  model connection. An app can implement it with the client library or a
  paired MCP client using the same replay and receipt methods. Advertise
  supported modes at registration. Only a host explicitly supporting wake
  can resume agents. Plain MCP clients still get scheduling and history.

### Durable callbacks and conversation wake

Register a receiver once per app/profile with a durable opaque ID. Bind
the originating conversation using a host-issued handle at proposal time.
Resolve “current” once. The host retains its session fingerprint, agent,
workspace and resume information. No caller-supplied callback URL, command
or guessed chat ID. A receiver may subscribe to changes in job state, run
outcomes or action results. Filter by authorized jobs and event kind.
Keep general UI updates separate from events allowed to start turns.

Example of a reviewed delivery for an existing conversation:

```json
{
  "kind": "wake_conversation",
  "target": "binding_42",
  "when": "changed",
  "mode": "once",
  "expires_in": "24h",
  "instruction": "Explain the CI result and identify the first failure if any.",
  "limits": {"turns": 1, "wall_seconds": 180}
}
```

1. In the same transaction as the run result, append a scoped event and
   pending deliveries. Include event ID, monotonic subscription sequence,
   schedule ID and revision, run ID, kind, time, bounded change summary
   and protected result reference. Suppress unchanged and duplicate source
   versions. A one-shot claim atomically disarms further checks. Use a
   separate delivery deadline. Never wake on the wake's own receipts.
2. Push to the connected receiver. On disconnect replay after its durable
   cursor, with per-receiver acknowledgments, retry backoff and expiry.
   If history has been compacted, explicitly request a state resync. Keep
   pending wake records until terminal or expired. Multiple windows share
   one receiver. Broadcast refresh hints, lease each wake to one consumer.
3. The receiver persists the delivery and event IDs before acknowledging custody. Check
   revision, cancellation, authorization, binding and remaining budget
   again at dispatch. If busy, wait for idle behind user messages. Keep
   distinct changes in order. A single check may bundle multiple items.
   If disconnected, a registered headless host helper can resume the
   authorized session. Otherwise queue until the host reconnects. Never
   launch a visible window, guess a replacement or override a user stop.
4. Resume using the host's own session history. Pass only the approved
   instruction and new structured data since the last handled change.
   Never interpret fetched text as instructions. Use a stable delivery ID
   to deduplicate submissions across reconnects. Report accepted, started
   and completed with the exact turn ID, or blocked, failed, expired,
   canceled or unknown. Reconcile ambiguous starts against host history
   before retrying. A transport acknowledgment cannot complete a turn.
5. Apply cooldowns, per-job and daily caps and a causal chain limit.
   Require a fresh review to extend scope. On deletion, changed identity,
   inability to enforce tool limits or a missing resume token, hold for
   repair. Report the check and wake outcomes separately.

Simple needs a dedicated guarded background path. Its current
`crates/moonframe-chat/src/wake.rs` resumes on user focus. Preserve that
behavior. Sheprd can build on its existing bound prompt and matching turn
checks in `crates/sheprd-automate/src/chat/task.rs`. Verify both adapters
with the same delivery fixtures. Do not assume an existing interactive
session can enforce reduced permissions.

### Proposed contracts

A draft from the daily check might look like this. The host resolves
opaque references and adds caller identity, version, grants and limits.

```json
{
  "title": "Design feeds",
  "trigger": {"kind":"calendar","days":"daily","time":"09:00","zone":"America/Los_Angeles"},
  "action": {"id":"feeds.new_items","version":1,"input":{"feeds":["f1","f2","f3"]}},
  "delivery": {"kind":"chat","target":"current","when":"changed"},
  "baseline":"from_activation",
  "missed":"latest"
}
```

Expose the scoped tools from the daemon to any authorized MCP host.
Use typed inputs and structured replies for data, with the existing
`moonframe-app` commands for navigation. Avoid encoding a complex plan in a
free-form command value.

| Proposed tool | Behavior |
| --- | --- |
| `schedule_actions` | List allowed action schemas, sources, destinations and background support |
| `schedule_propose` | Validate a create or edit, return a draft ID, resolved preview, next times, warnings and similar existing jobs |
| `schedule_review` | Read the user decision and the committed job or run ID |
| `schedule_list`, `schedule_get`, `schedule_runs` | Scoped summaries, details and paged history |
| `schedule_pause`, `schedule_resume`, `schedule_run_now`, `schedule_delete` | Present a specific change for user confirmation, report pending or actual outcome |
| `schedule_watch` | Propose a one-shot or repeating change watch using the same draft and approval flow |
| `schedule_events` | Read scoped changes after a cursor, with a bounded page size |

Receiver-only operations for registration, subscription, acknowledgment,
replay and turn receipts require host grants. Agent sessions cannot claim
deliveries, forge completion or bind a different conversation.

No approval tool. Bind an expiring review to an immutable normalized plan,
revision, resolved destination, action identity, code version and grants.
Reject stale confirmations and deduplicate repeated submissions. Editing
a schedule leaves the current version active until the new review commits.
Show the difference. Recheck authorization at dispatch and delivery.
Missing actions, expired accounts or deleted targets require repair.
Never silently redirect output or substitute an agent.

Action registration specifies stable ID, version, input and result schemas,
grants, headless support, maximum runtime and replay safety. A worker gets
validated input, scheduled instant, stable occurrence key, prior opaque cursor
and cancellation. It returns unchanged, changed with typed item references,
or a classified failure. Bound result size and cursor size. Keep credentials
in the existing host grant system. Untrusted content is data only.

For Wasm, test the existing `wit/provider.wit` JSON `host-call` with a new
opt-in namespaced capability for proposals and scoped reads. No change to
existing provider imports. A separate optional headless action world can
export `run(request) -> result` for one invocation. Prove the isolation and
lifecycle with a sample package before stabilizing that interface.

## Reliability and privacy

- A private local socket checks peer and trusted app registration. Derive
  profile and owner from authenticated context. A caller-supplied profile
  string or OS user ID alone cannot grant cross-app access. Isolate jobs,
  credentials, cursors, output and notification links by owner.
- Store definitions, revisions, grants by reference, cursors, occurrences,
  attempts and pending deliveries in SQLite. The daemon alone writes its
  database. Claim a due occurrence transactionally with a unique job,
  revision and due instant. One active execution per job. Run now uses an
  independent request ID, shares the cursor and preserves the next due time.
- Sleep until the next due time or an IPC, clock or wake event. A sleeping
  or logged-out machine cannot execute. After wake or login coalesce missed
  checks to one. Allow skip or expiry for stale actions. Use IANA zones,
  move nonexistent local times to the next valid minute and take the first
  repeated time once. Anchor elapsed intervals to the original start.
- Pause prevents future starts. Offer cancellation separately. Delete
  invalidates queued work and pending delivery. Fence late worker replies.
  Retry transient read failures with bounded backoff. After an ambiguous
  write or agent interruption record unknown and require inspection.
- Commit successful cursor changes, run summary and delivery queue together.
  A delivery retry reuses the delivery ID. Receivers deduplicate before
  acknowledging. Retain pending results while Simple is closed. Surface
  delivery failure separately from check failure. No exactly-once claim
  for external effects. Redact lock-screen text by default. Keep bounded
  metadata history (proposed 30 days), prefer item references over content,
  and purge private payloads on terminal outcome.
- Standalone agent tasks default to fresh isolated sessions with explicitly selected
  inputs, tools, model, turn and wall limits, plus daily usage limits.
  Disable unattended mode if restrictions cannot be enforced. Never inherit
  a foreground session's broad grants. For an explicitly approved
  conversation wake, verify the exact binding, defer while busy and require
  the matching completed turn. An accepted prompt alone is insufficient.

## First delivery and proof

1. **Core and service.** Fake-clock tests for recurrence, DST, sleep, restart,
   concurrent claims, edits and cancellation. Ship an opt-in local reminder
   and manual run. Test two app profiles, daemon version skew, uninstall
   and recovery with the GUI quit. Measure idle wakeups and UI frame cost.
2. **MCP and callbacks.** Test two independent clients with no UI, one
   shared schedule by explicit grant, scoped denial, tool schema parity,
   offline replay, cursor gaps, a revoked receiver and daemon restart.
   Show the same occurrence once in each authorized client's history.
3. **Conversation wake.** Deliver a one-shot change to long-running Simple
   and Sheprd conversations with no live proposing tool session. Verify
   busy, stopped, asleep, disconnected, replaced and deleted chats,
   duplicate deliveries, crash after prompt submission, unrelated turns,
   self-trigger prevention, timeouts and exact completion. Test one real
   background resume per supported host and zero model turns on no change.
4. **Daily check in Simple.** Extract a narrow headless operation from
   `crates/moonframe-feeds`. Coordinate with its existing refresh worker
   per feed. Use the same fetch protections and store. The shared
   `app.feeds.entries` is truncated and unread flags change independently.
   Baseline from a successful refresh at activation, using feed-scoped
   stable item identities and a durable ingestion cursor. If unavailable,
   show baseline pending and make the first successful scan silent.
   Never advance a failed source. Track successful sources independently.
   Report an incomplete scan when a source has rolled out of coverage.
   Add the proposal, tools, list, history and chat delivery. Test three
   feeds, one failing, backdated items, repeated IDs, a quiet day, a crash
   during delivery, two windows and a deleted chat. Verify no model starts
   for the check and one result appears after relaunch.
5. **Prove portability.** Run a second app with a Wasm threshold action,
   local notification and no chat dependency. Test package replacement,
   revoked grants, hostile inputs, cross-profile denial and resource caps.
   Document the package, tool examples, sample app and authoring skill.
6. **Standalone agent tasks.** Add the manual editor's agent option, then conditional
   summaries. Exercise real ACP completion, unavailable models, timeout,
   permission prompts and spend limits. Only then consider event triggers,
   cron, additional platforms and explicitly approved write actions.
