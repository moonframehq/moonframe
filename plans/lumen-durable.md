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

This is the destination, and the built-in tools cannot do it yet. On Linux
`run_command` works offline in a disposable copy for at most 30 seconds, so it
cannot push a branch or open a PR. Recovering those steps without review needs
dedicated push, PR and CI tools that can look up what already happened.

## Decisions

| Question | Decision |
| --- | --- |
| Who owns the worker? | `moonkit-lumen`. Sheprd, Simple and `lm` use it. |
| What may a hard reset lose? | The most recent commits, in exchange for speed. Use SQLite WAL with `synchronous=NORMAL` for ordinary state, as the roadmap does, with no disk sync per step. Keep the roadmap's action journal, with one sync per approved edit or external action. A worker crash loses no committed state. After a hard reset, the session waits for review. |
| Where does execution state live? | SQLite, in a separate optional crate, `moonkit-lumen-durable`. `moonkit-lumen` never links SQLite. Do not ship the append log, still uncommitted in the `perf/lumen-session-log` worktree, as a second new format unless its speedup is needed sooner. |
| Can a conversation continue while a run waits? | One active run per conversation, parked runs included. New prompts queue or fork. |
| What ships first? | Crash recovery for new sessions, milestones 0 to 3. Waits, child tasks and migration follow. |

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

- **Moonkit** at `4aa3617`, in `crates/moonkit-lumen/src/worker/`. This is 12
  commits after `032a011d`, which the roadmap and Sheprd's drafts pin.
  `session.rs` locks a session and validates its profile and workspace.
  `continuity.rs` saves complete tool batches and successful answers.
  `journal.rs` retains partial text for display only. `effects.rs` pauses
  recovery when an approved edit or MCP call may have run. `jobs/store.rs`
  retains bounded receipts and marks unfinished jobs interrupted.
- **Moonkit's runner** in `crates/moonkit-harness/src/runner.rs` keeps the
  iteration, tool loop detector, call IDs and other state in memory.
  `Host::checkpoint` runs after a whole batch and steering. A crash while the
  third tool runs can leave two completed results outside that checkpoint.
- **Sheprd**, in drafts split from the closed Sheprd #2981. [Core
  #3011](https://github.com/sheprd-labs/sheprd/pull/3011) links
  `moonkit-lumen` through `crates/sheprd-acp/src/lumen.rs`, with no worker
  copy of its own. [Recovery
  #3015](https://github.com/sheprd-labs/sheprd/pull/3015) adds
  `session/durable/drafts.rs` and `daemon/revival/moltis.rs`. Together the
  parent persists prompt IDs, attachments and drafts, reattaches to surviving
  workers and restores uncertain prompts as held. Old approvals expire. Simple
  also relies on the helper for execution.
- **Standalone `lm`** is a
  [terminal preview](https://github.com/moonframehq/moonframe/pull/989) in
  `apps/lumen/`. Its optional headless build runs text turns in process with
  in-memory history. It has no tools, journal or saved sessions yet.
- **Pi Durable** at `4df9a1d28c`, in `packages/durable/`. Its
  [specification](https://github.com/earendil-works/pi/blob/4df9a1d28c/packages/durable/docs/spec.md)
  describes atomic commits, durable submissions, task phases, ownership,
  signals and subscriptions. Read `src/harness/tool.ts` for replay policy and
  `src/harness/generation.ts` for interrupted attempts. Lumen should retain its
  stricter policy on requests that might already have been billed.

Before building on this code, land [Moonkit
#19](https://github.com/moonframehq/moonkit/pull/19), then Sheprd #3011 and
#3015 on a pin that includes its recovery fixes.

Coordinate the session and command contracts with the [Lumen
roadmap](https://github.com/moonframehq/moonframe/pull/979) tracks A, B, F, G,
J and L. Track B owns the session driver, F the sessions and journal, G the
effects, and J the children and jobs. Keep compatibility with existing
`moltis` session paths and profile names. Standalone `lm` uses the roadmap's
separate `lumen` profile. The [scheduler](scheduler.md) decides when to start
scheduled work. Each [automation](unattended-automations.md) can record the
run ID for an occurrence and look up its outcome after a restart.

## Ownership and interfaces

Implement this in Rust, with storage in a separate `moonkit-lumen-durable`
crate from the start. Moonkit's
[crate rules](https://github.com/moonframehq/moonkit#what-belongs-here) require
it, because apps linking different SQLite versions cannot share one program.

- `moonkit-lumen` defines the versioned state, the transitions and a narrow
  store trait behind its `worker` feature. Each trait call commits one whole
  transition, so callers cannot save half of one. Recovery policy stays here.
- `moonkit-lumen-durable` depends on `moonkit-lumen` and implements the trait
  with SQLite. `moonkit-lumen` never depends on it. An in-memory store serves
  the prototype and tests, and both stores pass the same conformance tests.
- The roadmap's session driver takes typed commands, emits ordered events and
  knows nothing about ACP. Pass it a store when opening a session. Keep the
  store out of `Platform`, which is installed once per process and covers
  paths, credentials and child processes. The ACP adapter only translates.
- Sheprd's helper, which Simple also bundles, and `lm` opt in by linking the
  crate. Without a store, the driver keeps today's snapshots and recovery flow.
- Extend `scripts/check-boundaries.sh` in Moonkit to ban `rusqlite` and
  `libsqlite3-sys` from `moonkit-lumen` with all features enabled.

| Owner | Responsibility |
| --- | --- |
| `moonkit-harness` | Expose versioned execution boundaries and the state needed to continue a turn. Keep the runner independent of SQLite, clocks, UI and process launch. |
| `moonkit-lumen` | Own admitted runs, provider and tool policy, durable state transitions, recovery decisions, the store trait and a redacted view of progress. |
| `moonkit-lumen-durable` | Own the SQLite schema and migrations, atomic commits, reset marker, action journal and attachment snapshots. Make no provider, tool or recovery decisions. |
| Sheprd ACP and daemon | Own user commands, drafts, permission UI, worker lifetime and external wake delivery. Reconcile immutable submission IDs with Lumen through the ACP adapter after reconnect. |
| Standalone `lm` | Run the driver in process without ACP, except for `lm acp`. Inspect saved work offline and resume explicitly. Offer unattended execution only when a wake service is available and authorized. |
| Simple and Sheprd clients | Attach to a view, display status and send explicit commands through the current owner. |

A **session** has one writer and any number of read-only viewers. A **run**
starts from one accepted submission and can span multiple model responses.
A **task** is a resumable unit such as a tool or child run. A **checkpoint**
records the committed results and the next legal step.

Open a session through distinct read-only and writable handle types, scoped to
profile, canonical workspace and session ID. Only a writable handle can
commit, and it holds the session lock. Each handoff, including a worker
restart or a host storing an offline Stop, commits a new writer generation
before any other change. Every store transition checks that generation in its
own transaction, and every approval challenge carries it. Reject queued writes
and answers from an older one. A hard reset can roll this counter back, so
always compare it together with the reset generation described below.

Each conversation has at most one active run. Waiting for a signal, approval
or child keeps that slot even when the worker exits. Queue later prompts or
fork explicitly. Steering can join the active run only at its next committed
batch boundary. Record the run ID and expected conversation head with each
checkpoint. Compare both in the transaction that claims a continuation and
again when advancing history. A mismatch stops dispatch and requires review.

Use these proposed commands to inspect and control runs.

```sh
lm runs
lm status RUN_ID
lm inspect RUN_ID
lm attach RUN_ID
lm resume RUN_ID
lm cancel RUN_ID
```

Listing, inspecting and attaching use read-only handles and never start work.
Attach, resume, fork and new session are distinct typed commands. Resume takes
a writable handle, then checks ownership, identity, current grants, remaining
budget and any uncertain effects first. Detach leaves execution with its
owner. Stop records cancellation even when the worker is offline. Fork creates
a separate identity without copying live tasks, approvals or permission to
repeat effects.

## Execution and recovery

### From an editable prompt to an immutable submission

Use distinct Rust types for `QueueId`, `SubmissionId` and `RunId`. Editing a
queue row preserves its identity. Before first dispatch, ACP freezes its
effective input, including the exact attachment bytes in private immutable
storage. Persist a new submission ID, the snapshot reference and a versioned
fingerprint over the canonical input, attachment contents, destination and
submission kind. Stream large files into bounded storage while fingerprinting.
After a disconnect, reuse that snapshot. Never reread a mutable path for a
retry. Editing a recovered prompt requires an explicit new submission and
leaves the previous receipt intact.

At each acknowledgement boundary, including ACP's handled-command cache,
validate the scoped ID and payload before returning a duplicate receipt.
Compare editable commands against their original command payload. For a
dispatch, verify the frozen payload against its fingerprint at both ends.
Reject mismatches before acknowledging or starting work. Keep queue acceptance
distinct from run admission. Reconcile by submission ID on reconnect. Hold
legacy prompts with uncertain delivery for review. Restored drafts stay unsent.

Keep an indexed receipt keyed by session, conversation and submission ID for
the conversation's lifetime. When deleting an answer, retain a compact
tombstone with the fingerprint, run ID and terminal status. A matching retry
returns that status with `AnswerExpired` and never starts work. Deleting a
conversation invalidates its namespace permanently. Reject requests for an
unknown or deleted scope without creating a replacement conversation.

### Run transitions

1. **Admit once.** In one transaction check the receipt first, claim the
   free conversation slot and record the frozen submission and initial run
   before acknowledging admission. An identical retry returns the original
   run and any retained answer, even while another run holds the slot.
2. **Record each model attempt.** Persist its destination, input checkpoint,
   attempt number and budget before dispatch. Save the completed response,
   usage and ordered tool calls before executing any tool. Keep partial
   output separate from provider history. Preserve destination-bound metadata
   privately and require consent for transfers.
3. **Record each tool independently.** Validate and authorize the effective
   arguments. Store intent before dispatch, execute outside the transaction,
   then record the result and effect certainty together. Only a settled
   call satisfies a dependency. Keep the model call separate from private
   host rewrites. Retain completed siblings even if another call fails or
   the process dies.
4. **Advance once.** Assemble paired calls and results in model order after
   the batch settles. Commit consumed steering IDs and the next checkpoint
   before the next request. Restore the iteration and retry limits, loop
   detection state, usage, remaining deadline and relevant tool visibility.
   Revalidate policy on every resume.
5. **Finish once.** Commit the final answer, usage and terminal outcome before
   acknowledging completion. A reconnect can retrieve that outcome without
   another model call. Release the active slot in the terminal transaction.
   Unresolved effects still block further dispatch in the affected scope.

### When Stop and completion race

Serialize Stop and completion through the same writer. If completion commits
first, Stop returns that terminal outcome. Otherwise persist `Cancelling`
before acknowledging Stop. With no live writer, the host takes a writable
handle to record it. The mark immediately covers the owned subtree.
Check the run and its ancestors when claiming work, creating children,
waking, dispatching, publishing local edits or committing results. Order the
actual dispatch and local publication against Stop through the same owner.
Keep external calls outside database transactions. A stale check before an
asynchronous handoff cannot authorize a later dispatch.

Cancel and drain owned work from the leaves up. Resume that cleanup after a
crash. Record late results only for usage and effect reconciliation. They
cannot advance history, wake a parent or replace the terminal outcome. Commit
`Cancelled` once local work has drained and outstanding remote effects have
been recorded for review. Keep those records until resolved.

### When a call may have run

A local transaction cannot guarantee exactly one external effect. If a
remote service accepts a request just before the worker dies, recovery
needs evidence from that service or a person.

Store the model-facing tool result separately from an `EffectState` enum.
Match exhaustively on `NotDispatched`, `Completed` and `Uncertain`. A timeout,
lost MCP response or sync error after a file rename can produce a failure
while the action remains uncertain. A missing outcome after intent is also
uncertain. Use the evidence below to reconcile it. Never clear the barrier
from a failure string or permission to continue alone.

| Last known state | Recovery |
| --- | --- |
| Confirmed non-dispatch | Retire the intent. Apply retry policy and recheck authorization before a fresh attempt. |
| Confirmed completion | Retire the intent and reuse the known result, including a definitive failure. |
| Uncertain execution | Retain the intent and block dependent work until reconciliation or explicit review. |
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

- Give waits and approvals a wall-clock expiry that keeps counting while the
  host is off. Give model and tool work a separate active-time budget that
  pauses while the run is parked, offline or waiting for approval. Save the
  time used at each checkpoint.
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
- Bind a single-use approval to the exact arguments, workspace, destination,
  policy revision, expiry and digest of each reviewed file and proposed
  replacement. Represent expected absence explicitly for a new file. Verify
  the preconditions when accepting an answer and immediately before publishing
  through a conditional write. On any mismatch invalidate the approval, show
  the new diff and require a fresh decision. If the adapter cannot enforce
  the preconditions, stop. A new writer generation invalidates old challenges.
  Issue a fresh one after a worker restart and reject delayed answers.
- Give each child a stable ID, parent, scoped context, subset of grants,
  budget and result. Support waiting for all, first success or failure.
  Cancel owned work from the leaves up. Count each result and its usage once.
  Keep existing background jobs opt-in and require explicit restart for
  interrupted legacy jobs.

## Storage and responsiveness

`moonkit-lumen-durable` keeps a private SQLite database in WAL mode behind one
writer per session.
`moonkit-sqlite` enables WAL but leaves `synchronous` alone, so set `NORMAL`
explicitly. Settle the schema after the runner prototype shows what state a
resume needs. Use one authoritative commit for each transition. A confirmed
final tool outcome retires its intent and satisfies the last dependency
atomically. Wake the parent in that transaction only if it still owns the
expected head and cancellation has not started. An uncertain result persists
the outstanding effect and blocks continuation.

| Records | Purpose |
| --- | --- |
| Sessions, conversations, entries | Workspace and profile identity, history, forks and ordered checkpoints |
| Submissions and runs | Request deduplication, input placement, phase, limits and terminal outcome |
| Tasks, dependencies and effects | Ownership, replay policy, dispatch evidence and individual results |
| Signals, waits and decisions | Event deduplication, deadlines, approval challenges and cancellation |
| Usage and commit sequence | Accounting and incremental client recovery |

Benchmark against the existing snapshot implementation. If history stays
outside SQLite, write immutable data first, then commit its reference with the
execution state. Never depend on two independently updated files agreeing.
Validate the referenced data before resuming, since a hard reset can lose it.

- Keep disk and provider calls off the UI thread. Stream the first fragment
  immediately, coalesce later progress, bound queues and page old history.
  Subscribe from a commit sequence and refresh a snapshot on a gap. Hidden
  views do no rendering work. Keep idle sessions free of periodic wakeups.
- Separate replaceable progress from critical records. Avoid a sync per
  token or per step, except for the action journal below. Prior Sheprd VM
  tests lost recent records under WAL with `NORMAL` sync, which is now the
  accepted trade-off. Test process death and power loss separately, and
  publish the measured loss window for each.
- Keep credentials, private reasoning and opaque continuation data out of
  public events, exports and logs. Bound retained inputs and tool outputs.
  Pin pending evidence until resolved. Release unreferenced attachment
  snapshots after settlement and retention expiry. Keep the compact receipts
  independent of answer and attachment retention.
- Import legacy sessions under the existing lock. Preserve paused actions,
  interrupted jobs and display-only text. Verify the new store before
  switching writers. Block older helpers from resuming stale copies.
  Missing, corrupt or incompatible state must leave the original intact.

### After a hard reset

With `NORMAL`, a power cut, kernel crash or forced reset can roll the database
back to an earlier consistent state. The lost commits may include a whole run,
a tool intent, a result, a Stop or a receipt, so a missing record no longer
proves that nothing ran. Detect this case instead of syncing every step.

- Keep a marker beside the database with its state (`open` or `clean`), the
  machine's boot ID and a reset generation. Every writer syncs `open` before
  its first commit, including a host that stores a Stop or an early signal
  while no worker runs. Opening a view never writes the marker.
- Write `clean` only on orderly exit, under the writer lock. First sync
  attachment snapshots and any history stored outside SQLite. Then checkpoint
  and sync the database, and confirm that no WAL frames remain. If any step
  fails, leave the marker `open`.
- On the next open, `clean` or an `open` marker from the current boot means
  the committed state is complete. Follow the normal recovery rules.
- An `open` marker from another boot, or a missing or unreadable one beside an
  existing database, means recent commits may be missing. Hold the whole
  session, even if no unfinished run is visible. Until a person reviews it,
  ignore wakes, admit nothing and do not retry reads, requests or tools. Say
  that recent progress may be missing.
- Commit and sync that hold with a new reset generation before replacing the
  old marker. A crash in between must find the old marker and hold again.
- Carry the reset generation in each submission. If an ID from an older
  generation has no receipt, reject it as `ReceiptUnknown`, even after the
  review. Apply this to ACP, `lm` and every other caller. Sending the prompt
  again requires an explicit new submission. Sheprd keeps such prompts held.
- Before dispatching an approved edit, MCP call or other external action, sync
  a journal entry naming the tool and target, as `effects.rs` does today.
  Remove it only after a checkpoint has synced the settled outcome. Review
  lists the remaining entries, including those whose run was lost.

## Delivery plan

Rough effort for one engineer, based on source inspection. Re-estimate after
the first crash test. Milestones 0 to 3 form the recovery release, for new
sessions only. It must also pass the release checks for process death, power
loss and performance.

Until milestone 6, review uncertain effects in Sheprd's existing permission
card. Its "I checked" answer clears every pending action at once, so milestone
3 must ask about each effect separately. Record whether the person found it
done or not done. An unanswered effect stays uncertain and keeps its barrier.

Milestone 0 is a runner prototype, before settling the schema. `run_loop` in
`runner.rs` keeps the iteration, loop detector, nudges, seen call IDs and
usage in local variables, and its caller holds the deadline. Turn them into
explicit, versioned state that can be saved and restored between steps. Prove
it with the scripted provider below and an in-memory store, on a branch from a
committed `feat/lumen` revision. Track B's driver must land before milestone 1
connects the store to it. Milestone 0 needs only the runner.

| Milestone | Exit criterion | Estimate |
| --- | --- | --- |
| 0. Runner prototype | Save and restore the loop state and deadline between steps in memory. List what the schema must hold. | 1 week |
| 1. Storage, admission and lookup | Create `moonkit-lumen-durable` and pass the boundary check. Settle the schema, reset marker and action journal. A lost acknowledgement returns the original run through the driver and the ACP adapter. | 2–3 weeks |
| 2. Resumable runner | Continue from a committed model response or complete tool batch with original limits and usage. | 2–3 weeks |
| 3. Individual tools | Pass the three-tool crash test below and review each uncertain effect separately. | 1–2 weeks |
| 4. Waits and approvals | Pass the CI wake test and reject expired or stale permission answers. | 1–2 weeks |
| 5. Child tasks | Restore dependencies and cancel one child without restarting or cancelling siblings. | 2–3 weeks |
| 6. Clients | Inspect, attach, resume and stop from CLI and desktop with consistent status. | 1–2 weeks |
| 7. Rollout | Pass migration, downgrade, power-loss and performance checks on supported hosts. | 2–3 weeks |

### First proof with a scripted provider

- [ ] Submit one prompt with a stable submission ID. Return three ordered tool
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

### Regression cases for recovery

Use controlled barriers around dispatch and commit, a fake clock for expiry
and a fresh process for each restart. Count actual calls and publications.

- [ ] Lose a successful MCP response, time out after dispatch and fail sync
  after a file rename. Each failure must survive reopening with an unresolved
  effect and no repeat action. A confirmed failure must settle normally.
- [ ] Change text under a reused ID at both ACP and Lumen. Expect rejection.
  Replace an attachment at the same path and verify retry uses frozen bytes.
  Edit a held prompt and verify its new submission preserves the old receipt.
- [ ] Race Stop with child creation, edit publication, wake and final commit.
  Force both orderings and restart during cleanup. Verify one terminal result,
  no dispatch or publication after Stop wins and no duplicate usage.
- [ ] Park a run, queue another prompt and wake the first. Verify exclusive
  ownership until settlement. Inject a changed head and expect no model call.
- [ ] Change a reviewed file before answering and again between approval and
  publication. Verify both attempts require a fresh diff and approval, and
  neither overwrites the new contents.
- [ ] Expire the answer, evict the in-memory receipt and retry after restart.
  Expect the original terminal status with no new billable call. Delete the
  conversation and verify a delayed retry cannot recreate it.
- [ ] Cut a VM's power after a tool acted and before its records reached disk.
  Repeat with a run that had just left a wait, and with a Stop. Expect a
  database that opens, a review hold and no automatic repeat. Kill only the
  worker at the same points and expect normal recovery with no lost commits.
- [ ] Store a Stop and an early signal with no worker running, then cut power.
  Expect a review hold, never a resumed run or a trusted `clean` marker.
- [ ] Lose a whole run, including its admission, after an approved edit. Expect
  a held session whose review names the edit. Retry the old submission through
  ACP and `lm`, before and after review, and expect no model call.
- [ ] After a reset, kill the worker before and after syncing the hold and
  around the marker replacement. Every reopening must still hold the session.
- [ ] Fail an attachment sync, then the final checkpoint, during orderly exit.
  The marker must stay `open` each time.
- [ ] Hand a session to a new writer while the old one has a queued commit and
  an open approval. Both must fail. Repeat after a hard reset rolls the writer
  generation back. A read-only handle must never commit or take the lock.
- [ ] Run the submission, Stop and recovery cases against the driver directly
  and through the ACP adapter. Expect the same outcomes.
- [ ] Leave two uncertain effects and resolve one. The other must still block.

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
