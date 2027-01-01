# Lumen Durable

**Proposed.** Give a Lumen run an identity and a lifetime independent of the
worker executing it. Start with recovery after a crash. Then let a run wait
for CI, a person or another agent without keeping a worker alive.

> Fix this issue, open a PR, wait for CI, address failures and tell me when
> the change is ready for review.

If the machine reboots overnight, the morning view should show which commit
was tested, which actions finished, what is still pending and whether anything
needs review. A lost acknowledgement must never be a reason to create a second
PR. Opening the view must never trigger a model call.

## Where it pays off

| Use case | Value | What changes for the person |
| --- | --- | --- |
| Long refactors and remote development | High | Reconnect from another device and continue from verified work after a worker dies. |
| CI and PR maintenance | High | Wait hours for a specific check or review without a running model. Resume only for the relevant revision. |
| Parallel agents | High | Keep completed results, inspect dependencies and resolve one interrupted child without restarting siblings. |
| Mobile approvals | High | Review a pending operation later, with the current diff and a fresh authorization. |
| Simple and scheduled automations | High | Resume a report when a document arrives. Preserve progress between wakes and explain missed deadlines. |
| Local inference | Moderate | Keep completed model responses and tools. A partially generated answer may still be lost. |
| Short interactive chats | Low | Recover a lost acknowledgement. Keep first-token latency and idle resource use unchanged. |

The first product test is whether people can finish interrupted work without
reconstructing a prompt or checking every previous action themselves. Measure
how many interrupted runs resume safely, how often review is necessary, how
many completed calls are reused and whether any external action repeats.

## What exists

These are development snapshots, and the standalone CLI is proposed. Recheck
the versions bundled by each client before enabling recovery.

- **Moonkit** at `4aa3617`, in `crates/moonkit-lumen/src/worker/`.
  `session.rs` locks a session and validates its profile and workspace.
  `continuity.rs` saves complete tool batches and successful answers.
  `journal.rs` retains partial text for display only. `effects.rs` pauses
  recovery when an approved edit or MCP call may have run. `jobs/store.rs`
  retains bounded receipts and marks unfinished jobs interrupted.
- **Moonkit's runner** in `crates/moonkit-harness/src/runner.rs` keeps the
  iteration, tool loop detector, call IDs and other state in memory.
  `Host::checkpoint` runs after a whole batch and steering. A crash while the
  third tool runs can leave two completed results outside that checkpoint.
- **Sheprd** at `61f08c0f27`, in `crates/sheprd-acp/src/session/durable.rs`
  and `daemon/revival/moltis.rs`. The parent persists prompt IDs, attachments
  and drafts, reattaches to surviving workers and restores uncertain prompts
  as held. Old approvals expire. Simple also relies on the helper for execution.
- **Pi Durable** at `4df9a1d28c`, in `packages/durable/`. Its
  [specification](https://github.com/earendil-works/pi/blob/4df9a1d28c/packages/durable/docs/spec.md)
  describes atomic commits, durable submissions, task phases, ownership,
  signals and subscriptions. Read `src/harness/tool.ts` for replay policy and
  `src/harness/generation.ts` for interrupted attempts. Lumen should retain its
  stricter policy on requests that might already have been billed.

Coordinate the session and command contracts with the
[Lumen roadmap](https://github.com/moonframehq/moonframe/pull/979) tracks A,
B, F, J and L. Keep compatibility with existing `moltis` session paths and
profile names. The [scheduler](scheduler.md) decides when to start scheduled
work. Each [automation](unattended-automations.md) can record the run ID for
an occurrence and look up its outcome after a restart.

## Ownership and interfaces

Implement this in Rust. Start with a private durability module in
`moonkit-lumen`. Extract a `moonkit-lumen-durable` crate if another consumer
needs the same contracts independently.

| Owner | Responsibility |
| --- | --- |
| `moonkit-harness` | Expose versioned execution boundaries and the state needed to continue a turn. Keep the runner independent of SQLite, clocks, UI and process launch. |
| `moonkit-lumen` | Own admitted runs, provider and tool policy, durable state transitions, recovery decisions and a redacted view of progress. |
| Sheprd ACP and daemon | Own user commands, drafts, permission UI, worker lifetime and external wake delivery. Reconcile command IDs with Lumen after reconnect. |
| Standalone `lm` | Run in process, inspect saved work offline and resume explicitly. Offer unattended execution only when a wake service is available and authorized. |
| Simple and Sheprd clients | Attach to a view, display status and send explicit commands through the current owner. |

A **session** has one writer and any number of read-only viewers. A **run**
starts from one accepted submission and can span multiple model responses.
A **task** is a resumable unit such as a tool or child run. A **checkpoint**
records the committed results and the next legal step.

Proposed commands for an existing run:

```sh
lm runs
lm status RUN_ID
lm inspect RUN_ID
lm attach RUN_ID
lm resume RUN_ID
lm cancel RUN_ID
```

Listing, inspecting and attaching never start work. Resume checks ownership,
identity, current grants, remaining budget and any uncertain effects first.
Detach leaves execution with its owner. Stop records cancellation even when
the worker is offline. Fork creates a separate identity without copying live
tasks, approvals or permission to repeat effects.

## Execution and recovery

1. **Admit once.** Carry a stable command ID through ACP to Lumen. Scope it
   to the session and record the submission, input reference and initial run
   together before acknowledging. An identical retry returns the same run
   and any stored answer. Reject a changed payload under the same ID. Keep
   drafts, queued follow-ups and steering distinct. A restored draft stays
   unsent. Hold legacy prompts whose delivery cannot be established.
2. **Record each model attempt.** Persist its destination, input checkpoint,
   attempt number and budget before dispatch. Save the completed response,
   usage and ordered tool calls before executing any tool. Keep partial
   output separate from provider history. Preserve destination-bound metadata
   privately and require consent for transfers.
3. **Record each tool independently.** Validate and authorize the effective
   arguments. Store intent before dispatch, execute outside the transaction,
   then commit the outcome and any dependency it satisfies together. Keep
   the original model call separate from private host rewrites. Retain
   completed siblings even if another call fails or the process dies.
4. **Advance once.** Assemble paired calls and results in model order after
   the batch settles. Commit consumed steering IDs and the next checkpoint
   before the next request. Restore the iteration and retry limits, loop
   detection state, usage, remaining deadline and relevant tool visibility.
   Revalidate policy on every resume.
5. **Finish once.** Commit the final answer, usage and terminal outcome before
   acknowledging completion. A reconnect can retrieve that outcome without
   another model call. An explicit Stop persists before cancellation reaches
   children. Never revive a cancelled run. Preserve unresolved effects for
   inspection even after cancellation.

A client can lose a reply after either side committed. On reconnect the
parent queries the original submission ID before deciding whether to offer
resend. The parent owns unsent input. Lumen owns the outcome of admitted
work. If the helper lacks this capability, retain today's held-prompt flow.

### When a call may have run

A local transaction cannot guarantee exactly one external effect. If a
remote service accepts a request just before the worker dies, recovery
needs evidence from that service or a person.

| Last known state | Recovery |
| --- | --- |
| Result committed | Reuse it, including a recorded failure. |
| Confirmed unsent model request or explicit rate rejection | Follow the existing bounded retry and backoff rules. |
| Provider may have accepted a billable request | Retrieve by provider handle when supported. Otherwise pause for review before spending again. |
| Read interrupted | Retry only if both saved and current policy permit replay and the input is still valid. |
| File edit interrupted | Compare the current file with expected before and after content. Pause on divergence or insufficient evidence. |
| Remote job or PR creation interrupted | Look up a stable external identity. Reuse an idempotency key only where the service guarantees its semantics. Ask on ambiguity. |
| Unknown MCP call or arbitrary shell command interrupted | Require review. Never infer replay safety from the tool name alone. |
| Storage outcome unknown | Stop dispatch, reopen under the writer lock and inspect the last committed state. |

Follow the distinction between reads and uncertain actions in
`moonkit-workflow::Run::recover`. Reuse its existing workflow support for
predefined steps around Lumen runs. A dynamically generated tool batch also
needs individual results, provider ordering and per-call authorization.

## Waiting without a worker

- Persist the wait condition, correlation key, deadline and cancellation
  state. Register the key before triggering a remote operation. Store early
  signals so an event racing the transition to waiting cannot get lost.
- Authenticate the source, check the run and expected revision, deduplicate
  deliveries and commit the winning signal, timeout or cancellation once.
  Ignore stale events. On wake, recheck the external state if it can change.
- Let the host arm the earliest deadline or deliver an event. A parked run
  holds no worker, open model request or polling loop. With no host service,
  standalone Lumen checks due work on explicit resume. Show this limitation
  before offering background work.
- Persist the proposed operation and expiry for a human decision. After a
  worker restart, issue a fresh challenge bound to the exact arguments,
  workspace, destination and current policy. Reject old answers. Recompute
  the preview if the file changed.
- Give each child a stable ID, parent, scoped context, subset of grants,
  budget and result. Support waiting for all, first success or failure.
  Cancel owned work from the leaves up. Count each result and its usage once.
  Keep existing background jobs opt-in and require explicit restart for
  interrupted legacy jobs.

## Storage and responsiveness

Prototype a private SQLite database in WAL mode behind one writer per
session. Use one authoritative commit for each transition. For example,
saving a tool result, retiring its pending effect and making the parent
runnable must succeed or fail together.

| Records | Purpose |
| --- | --- |
| Sessions, conversations, entries | Workspace and profile identity, history, forks and ordered checkpoints |
| Submissions and runs | Request deduplication, input placement, phase, limits and terminal outcome |
| Tasks, dependencies and effects | Ownership, replay policy, dispatch evidence and individual results |
| Signals, waits and decisions | Event deduplication, deadlines, approval challenges and cancellation |
| Usage and commit sequence | Accounting and incremental client recovery |

Compare SQLite with the existing snapshot implementation and the experimental
`perf/lumen-session-log` append format. If history stays outside SQLite, write
immutable data first, make it durable, then commit its reference with the
execution state. Never depend on two independently updated files agreeing.
Validate the referenced data before resuming.

- Keep disk and provider calls off the UI thread. Stream the first fragment
  immediately, coalesce later progress, bound queues and page old history.
  Subscribe from a commit sequence and refresh a snapshot on a gap. Hidden
  views do no rendering work. Keep idle sessions free of periodic wakeups.
- Separate replaceable progress from critical records. Avoid a sync per
  token. Measure a power-safe commit policy for intent, admission and results.
  Prior Sheprd VM tests lost recent records under WAL with `NORMAL` sync.
  Test process death and power loss separately before claiming guarantees.
- Keep credentials, private reasoning and opaque continuation data out of
  public events, exports and logs. Bound retained inputs and tool outputs.
  Pin pending evidence until resolved. Define deletion and retention for
  completed runs, attachments and deduplication receipts.
- Import legacy sessions under the existing lock. Preserve paused actions,
  interrupted jobs and display-only text. Verify the new store before
  switching writers. Block older helpers from resuming stale copies.
  Missing, corrupt or incompatible state must leave the original intact.

## Delivery plan

Rough effort for one engineer, based on source inspection. Re-estimate after
the first crash test. The first three milestones form the recovery release.

| Milestone | Exit criterion | Estimate |
| --- | --- | --- |
| 1. Admission and lookup | A lost acknowledgement returns the original run through ACP and headless APIs. | 1–2 weeks |
| 2. Resumable runner | Continue from a committed model response or complete tool batch with original limits and usage. | 2–3 weeks |
| 3. Individual tools | Pass the three-tool crash test below, including uncertain effects. | 1–2 weeks |
| 4. Waits and approvals | Pass the CI wake test and reject expired or stale permission answers. | 1–2 weeks |
| 5. Child tasks | Restore dependencies and cancel one child without restarting or cancelling siblings. | 2–3 weeks |
| 6. Clients | Inspect, attach, resume and stop from CLI and desktop with consistent status. | 1–2 weeks |
| 7. Rollout | Pass migration, downgrade, power-loss and performance checks on supported hosts. | 2–3 weeks |

### First proof with a scripted provider

- [ ] Submit one prompt with a stable command ID. Return three ordered tool
  calls. Commit two results, then kill the worker during the third.
- [ ] Reopen the same session. Assert that the first model request and two
  completed tools each ran once. Exercise both a replayable read and an
  uncertain edit as the third call. The edit must wait for review.
- [ ] Continue without inserting the original prompt again. Check paired
  tool history, steering placement, remaining limits and usage.
- [ ] Kill the worker after the final commit and before acknowledgement.
  Retry the original command. Return the saved answer with no additional
  provider request, tool dispatch or duplicate transcript entry.

### Second proof with a simulated CI service

- [ ] Register a signal, start a build with an idempotency key, persist the
  wait and exit the worker. Deliver the result and reopen in a new process.
  Verify one build and one continuation for the expected revision.
- [ ] Repeat with an early webhook, duplicate delivery, wrong revision,
  crash after triggering but before saving the wait, timeout and Stop.
  Check that no expired or cancelled task wakes.

### Release checks

- [ ] Exercise competing writers, SSH loss, daemon restart, real reboot,
  abrupt VM power loss, disk failure, revoked credentials and changed files.
- [ ] Benchmark both builds back to back on the same machine. Report first
  visible token latency, tool dispatch latency, commit and reopen p50/p95,
  bytes written, sync calls, peak memory and idle wakeups. Include long
  histories, parallel tools, many parked runs and a slow subscriber.
- [ ] Opt in new sessions first. Verify legacy readers and rollback before
  migrating saved sessions. Publish the measured loss window for progress
  and the recovery policy for every enabled tool.

Defer generic transactional documents, rewindable extension state, browser
and cloud storage adapters, deterministic script replay and hot-reloaded task
definitions. Revisit them when a concrete Lumen consumer needs them.
