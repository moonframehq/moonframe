# Lumen, the built-in agent for Sheprd and Simple

Lumen uses the shared Moonkit runner extracted from Moltis. New helpers
advertise `lumen`. The original `moltis` command remains an alias and the
existing ACP transcript and Simple plugin keys stay stable across upgrades.
References to Moltis below include the upstream project and earlier builds.

Use **one runner in Moonkit, one chat integration in Sheprd, and two native
settings pages**. A person with neither Codex CLI nor Claude Code installed
can choose a provider, sign in, detect models, start a chat, watch the answer
arrive during tool use, stop it, and resume after restarting. Keep existing
agents, their defaults, and their sign-ins intact.

## Integration prerequisites

Choose the consumer first. These snapshots use different worker versions.
The table identifies source checkouts. A released helper may lack Lumen.
For either desktop app, build the helper from the listed Sheprd revision
with `cargo build --locked -p sheprd-acp --features lumen`. On Unix, use
`--features lumen-local` for local inference.

| Consumer and checkout | Moonkit revision | Setup |
| --- | --- | --- |
| Simple in [Moonframe #974](https://github.com/moonframehq/moonframe/blob/b973a8075a81866e9ce5e37d0385f7691e20cc5a/Cargo.toml) | `b7705d54` via [Sheprd `a8bed7188`](https://github.com/sheprd-labs/sheprd/blob/a8bed7188e08e8df20232374c8edc20204060f48/Cargo.toml) | Use this helper for the original Simple tests. Open Settings → Models. |
| [Sheprd combined snapshot `56c80519`](https://github.com/sheprd-labs/sheprd/blob/56c80519c2112f4ae0beb4dc4186a2f751c26840/Cargo.toml) | `032a011d` with `moonkit-lumen` | Enable [Settings → Labs → Lumen](https://github.com/sheprd-labs/sheprd/blob/56c80519c2112f4ae0beb4dc4186a2f751c26840/crates/sheprd-acp/README.md#L41-L45) before opening Models or starting a desktop chat. It defaults to off. |
| [Moltis #1434 at `fdbc4d5`](https://github.com/moltis-org/moltis/blob/fdbc4d5915c42464aae85832d781d640c2579ea7/Cargo.lock) | `b7705d54` | Run the gateway fixture with and without `moonkit-runner`. No Sheprd helper required. |
| [Standalone preview `d1e3c241`](https://github.com/moonframehq/moonframe/blob/d1e3c241c614655a4e3f01d7f5a8e4486b8e098f/apps/lumen/Cargo.toml) | `4aa36172` with `headless` | The text client calls the harness directly. It does not exercise the ACP worker or desktop profiles. |

Sheprd closed [the combined draft](https://github.com/sheprd-labs/sheprd/pull/2981)
without merging it. Use the combined snapshot above to reproduce the full
set of Sheprd checks below. For development, start with
[core chat and manual setup](https://github.com/sheprd-labs/sheprd/pull/3011)
and select the draft containing the behavior under test.

| Sheprd check | Additional draft |
| --- | --- |
| Provider management and `sheprd-client` SSH fixture | [Local and SSH client](https://github.com/sheprd-labs/sheprd/pull/3012) |
| Desktop Models page | [Settings](https://github.com/sheprd-labs/sheprd/pull/3013), based on the provider client |
| Child progress and token counts | [Chat activity](https://github.com/sheprd-labs/sheprd/pull/3014) |
| Drafts, backend round trip and reboot script | [Recovery](https://github.com/sheprd-labs/sheprd/pull/3015) |
| Extended headless tests, provider scripts and backpressure | [Integration tests](https://github.com/sheprd-labs/sheprd/pull/3016) |
| ACP comparison and memory scripts | [Benchmarks](https://github.com/sheprd-labs/sheprd/pull/3017) |

Run Simple's SSH and packaging checks from a Moonframe checkout containing
[the Simple integration](https://github.com/moonframehq/moonframe/pull/974).
Earlier checkouts lack the `remote_moltis` target and can ignore the packaging
flag. For a newer checkout, read its Sheprd pin before building the helper.
The two apps use separate profiles. SSH management requires approval for
the selected host and profile.

## Implementation status

The checklist below is the release target. Its unchecked entries require
a final parity review, including features already implemented in part.

- Moonkit's `moonkit-local` keeps native inference dependencies out of
  network-only builds. The extracted `moonkit-lumen` crate owns the worker
  and provider service. The helper supplies platform policy and the runtime.
- Moltis uses shared contracts, catalogs and setup helpers. Its optional
  `moonkit-runner` adapter uses existing Moltis clients and authentication.
  It can run plain streams, native tool streams with or without telemetry
  sampling, and plain Chat Completions without callbacks. Gateway
  `chat.send_sync` still uses a stream. A nested agent exercises the
  nonstreaming path. Check cooldowns, cancellation, attribution, history
  and replay prevention with isolated loopback fixtures in both builds.
- At Moonkit `032a011d`, exercise the provider suite with
  `cargo test --locked -p moonkit-providers --features http` and repeat
  with `--all-features` in place of `--features http`. The native paths
  bound fragmented tool calls, release finished streams and evict idle
  WebSockets after 55 seconds.
  GenAI's native Gemini and Cohere decoders still rely on SDK buffering and
  UTF-8 handling. Use the native Moonkit transport for Responses streaming.
- Moltis replays private reasoning, signatures and original tool IDs only
  when it can match the client that produced them. Replacing credentials
  at the same endpoint preserves visible history and paired tool results
  with new IDs. Clients without a stable account identity lose private
  context when rebuilt, even if the credentials did not change. The
  restart test reopens the saved session with fresh gateway objects in
  the same process.
- Moltis's `harness_gateway` test passed with both `agent` and
  `agent,moonkit-runner` on the pinned nightly. The in-process gateway
  delivers the first delta before the loopback provider releases a tool
  request. It checks the edited command reaches the approver, runs once
  on approval and never runs on denial or a hook block. Both paths
  persist the answer and emit one terminal frame. The restricted-host
  cases ran with Linux Landlock enforced for file access. They count
  actual writes even on a nonzero command exit. Container diagnostics on
  stderr cannot cause a host command to run twice under one approval.
  Compaction retains the current prompt once and the final message index
  points to the saved answer.
- The worker supports approved foreground subagents with read-only tools.
  Stopping one child leaves siblings running. Separate grants cover title
  generation, image description and compaction. The private memory writer
  remains disabled. Both settings pages support reviewed local credential
  import and direct SSH management with a verified host key and a grant
  for the selected profile. Remote helpers reject imports.
- A model change can require a separate history transfer approval. The
  prompt names the old and new destinations. Declining sends no prompt.
  The runner strips private reasoning, tool metadata and provider IDs
  before an authorized transfer. A completed batch of tools and steering
  is checkpointed before the next request. If interrupted during a batch,
  check for effects before repeating an action. An idle Simple chat can
  refresh its model list on a compatible local helper. A removed model
  requires reselection.
- On Linux, set `SHEPRD_TEST_REMOTE_ACP` to the absolute path of the
  matching Sheprd helper. From the Sheprd checkout run
  `cargo test --locked -p sheprd-client --test remote_moltis -- --ignored`.
  The test uses private OpenSSH keys, a disposable sshd and two loopback
  providers with the same model ID. The management
  channel pins the host key and suppresses local environment and agent
  forwarding. Ordinary chats use the host's configured SSH behavior.
  A failed management transport invalidates every copy of the grant.
- Simple's native provider also passed the Linux OpenSSH reconnect test.
  In the [Simple checkout](#integration-prerequisites), set
  `MOONFRAME_TEST_MOLTIS_ACP` and `MOONFRAME_TEST_OLD_ACP` to absolute
  paths to private copies of the matching helper and a pre-Moltis helper,
  respectively. Run `cargo test --locked -p moonframe-chat
  --test remote_moltis -- --ignored`. A dropped connection reattached
  to the original answer without another request. The fixture checks
  an older remote helper, revoked grants, no local fallback and distinct
  profile choices. It exercises the native provider below the UI.
- Local inference reserves a model while a request uses it. A cancelled
  GGUF load may still finish inside the native library. The service keeps
  the load permit until then and discards the result.
- Offline tests cover gated text before and after tool execution, SSE
  and custom Responses WebSocket routing, permission and cancellation,
  retry boundaries, profile isolation and shared CPU inference using
  generated GGUF weights. Settings captures use synthetic accounts.
  The desktop benchmark below checks when text actually appears.
- Sheprd pins terminal and daemon chats to its own profile, including
  switches into Lumen. Simple sets its profile on headless launches.
  A new login or key rotates model choices even at the same endpoint.
  Concurrent helpers share a refresh and stale operations cannot restore a
  signed-out credential. Sign-out clears local access only.
- On Linux, run `python3 scripts/test-provider-login.py /path/to/sheprd-acp`
  from Sheprd. A private network isolates the Codex callback port.
  The fixture checks both profiles, automatic and manual denial, swapped
  callback states, listener reuse, cancellation and response privacy headers.
  The service tests exercise successful Codex and Kimi login with simulated
  issuers. A separate disposable test build pointed Copilot's second
  exchange at loopback and verified the path from device code through
  enterprise origin binding, discovery, credential reload and sign-out.
  The shipping helper keeps the fixed GitHub exchange address. No live
  issuer or browser session was used.
- Sheprd's `scripts/test-provider-keyring.py` exercises the Linux Secret
  Service with a disposable session bus and keyring. It covers missing
  storage, profile isolation, credential rotation and sign-out. Pass the
  path to a helper built with `lumen` or `lumen-local`.
- For an offline Linux packaging test, use `python3 scripts/test-provider-gguf.py
  /absolute/path/to/sheprd-acp --synthetic --exhaust-context` in Sheprd.
  This relocates the local-enabled executable and seeds temporary settings
  and generated weights. Six concurrent launches shared one host per profile.
  Two chats using the same model ID returned distinct profile-specific text.
  The test covers cancellation, stale socket recovery, restart from cache,
  incomplete replies, unload and removal. MLX still requires an Apple Silicon
  host with a compatible Python and MLX-LM installation.
- On Linux, `python3 scripts/test-provider-gguf.py target/debug/sheprd-acp
  --download` from the Sheprd checkout uses a `lumen-local` helper and
  temporary profile. It verifies the public TinyStories GGUF digest,
  streams real CPU output, cancels the turn, unloads the model and
  removes the registration. This text completion fixture can generate
  until its 2,048-token window fills. Add `--exhaust-context` to verify
  that a truncated reply is identified as incomplete.
- File tools run inside the workspace capability. Approved shell commands
  run offline in a disposable copy on Linux x86-64 and arm64. Shell changes
  are discarded. A missing sandbox blocks execution. Use the file tools for
  persistent edits.
- The Moonkit runner decides whether a model request can be retried. The
  Sheprd session leaves automatic network recovery to it. An explicitly
  rejected request, such as a 429, can move to an approved fallback before
  output or tool use. An empty stream, lost response or generic 5xx can
  mean an accepted request. Stop even if no text was visible yet.
  A context error in an accepted stream means an incomplete reply. Only
  a clear rejection before generation allows automatic context recovery.
  Run Moonkit's `cargo test --locked -p moonkit-providers --all-features --test http
  replay::` to exercise the runner and transports against loopback servers.
- Background delegation requires a separate grant for one task on the active
  model. The job receives no tools or parent history. Stored status and
  results belong to the chat and model. Reopening a chat marks unfinished
  jobs interrupted. It never submits them again automatically. The worker
  permits two concurrent jobs per chat and four launches per turn, each
  limited to two minutes and 16 KiB of output. Results need a separate
  grant. The chat retains up to 32 records and prunes completed jobs
  older than 24 hours on access.
- Simple counts a failed subagent call as stopped only when its activity
  reports cancellation under the same call ID. Other failures keep their
  status. Both clients receive an unknown token count when a provider
  omits usage.

## Which Moltis turns use Moonkit

Moltis chooses the runner before sending the first request. A failed
Moonkit turn never starts over on the original runner. The following
conditions apply only to Moltis's opt-in gateway integration.

- Each destination must support the adapter, currently the OpenAI client
  or a forwarding registry wrapper. Tool mode and native tool support
  must agree across the chain. Images require vision at every destination.
- The adapter requires the full registry. A lazy wrapper exposing
  `tool_search` makes a turn [ineligible](https://github.com/moltis-org/moltis/blob/fdbc4d5915c42464aae85832d781d640c2579ea7/crates/agents/src/runner/moonkit.rs#L63-L72)
  even in full mode. Require removal of tools on the second loop detection,
  a tool-result compaction ratio of 75, a preemptive overflow ratio of 90
  and a compaction minimum of exactly three iterations.
- Plain means the registry is empty, tool choice is disabled or the active
  set is explicitly empty. With executable tools, Moonkit supports native
  streaming with sampling on or off. The guest tool `virtual_mac` must be
  absent or excluded by the active list. Text-tool recovery and other
  unsupported policy combinations retain the original runner.
- Nonstreaming turns require plain Chat Completions on every destination
  and no event callback. Nonstreaming Responses, tool execution and
  callback-driven turns retain the original runner. Explicit `stream_only`
  and gateway chats with no registered tools use a separate chat path
  outside both agent loops, as do direct calls for titles and summaries.

At Moltis `fdbc4d5`, run both commands from the repository root. The
[sampled tool fixture](https://github.com/moltis-org/moltis/blob/fdbc4d5915c42464aae85832d781d640c2579ea7/crates/gateway/tests/harness_gateway/sampled_tools.rs#L61-L66)
checks the runner recorded in the trace. Verify the selected runner and
approval outcomes in both builds before reporting parity.

```sh
cargo test --locked -p moltis-gateway --no-default-features --features agent --test harness_gateway
cargo test --locked -p moltis-gateway --no-default-features --features agent,moonkit-runner --test harness_gateway
```

## Restarting a Sheprd chat

Use the built-in ACP worker for both direct chats and daemon-managed
chats. With the feature enabled, `sheprd-acp new lumen` creates a
daemon-managed chat. `SheprdBackend` creates the same kind of chat with
`Agent::Moltis`. Local clients and multiplex v3 clients share its thread,
session and interactive ACP stream. The provider profile is `sheprd`.

On a daemon restart, reattach to a surviving worker. After a machine
restart, automatic recovery can reopen active sessions offline. Leave
idle chats, pending approvals and chats that opted out dormant. Use the
original thread and native session when waking a chat. If a saved session
cannot load, keep it available for a retry. Never substitute a blank
conversation or send a synthetic continuation.

Before the daemon sends an initial prompt, it stores the native session
ID with the pending creation request. Retries reuse the original ACP
command ID so that a lost receipt cannot create a second turn.

Recovered partial replies are for display. Interrupted and queued prompts
remain held for review, including their original IDs and attachments.
Review any interrupted file changes before explicitly sending again.
Approvals expire with the worker. Draft recovery covers acknowledged text
on retained sessions. The latest unsaved edits or streamed bytes can
still be lost on sudden power failure.

The [original Simple helper](https://github.com/sheprd-labs/sheprd/blob/a8bed7188e08e8df20232374c8edc20204060f48/crates/sheprd-acp/src/moltis/journal.rs#L232-L237)
syncs the first fragment before display. The [extracted worker](https://github.com/moonframehq/moonkit/blob/032a011d24b55bec0dabdabdefff7decfa2d3d3e/crates/moonkit-lumen/src/worker/journal.rs#L147-L195)
writes before display and schedules its first sync after 250 ms. A durable
checkpoint can supersede the journal sooner. Later syncs batch new writes
in 250 ms windows. The journal retains up to 4 MiB of partial text per
segment. A process restart can recover written bytes while the first sync
is pending. A power cut can lose even the first visible fragment.

At Moonkit `032a011d`, run `cargo test --locked -p moonkit-lumen --features
worker --lib first_text_is_readable_while_its_flush_is_pending` to verify
readability before sync. For the proposed recovery tests, start from a
durable session and wait for the first visible fragment. Gate the journal
flush explicitly and hold the stream open to prevent a final checkpoint
from masking the result.

| Interruption | Before the first journal sync | After the first successful file and directory sync |
| --- | --- | --- |
| Kill only the worker | Recover the written first fragment | Recover the synced fragment |
| Cut VM power | Allow loss of the unsynced suffix | Recover the synced fragment from the saved session |

Check the native session and the daemon index separately. In every case
preserve the last durable checkpoint and verify that recovery never
resends the prompt or repeats an action.

Sheprd desktop saves up to 64 drafts of up to 32 KiB each locally, with
500 ms coalescing. These private files contain plaintext. Simple keeps
its composer local. If delivery is uncertain, Simple offers Restore draft
or Dismiss. Restoring does not send. File references still need their
original files.

In Sheprd, run `cargo test --locked -p sheprd-acp --features lumen --test
sheprd_backend_e2e` for the client round trip and the binary's
`daemon::tests::reboot::moltis` tests for recovery policy. On Linux,
`python3 scripts/test-moltis-reboot.py target/debug/sheprd-acp` kills
isolated processes and changes the private database's boot identity.
Add `--provider-first` to close the stream before the worker exits.

The daemon uses SQLite WAL with `synchronous=NORMAL`. It requests a passive
checkpoint when creating a Lumen chat and when entering an approval wait.
Sudden power loss can lose recent chat records and command receipts.
In a KVM power cut, the daemon lost
both newly created chat records. The worker's separate recovery journal
keeps its own sync policy.

An orderly Ubuntu 24.04.5 KVM reboot with the installed systemd user
service and a loopback provider restored both session IDs, an acknowledged
draft, the partial reply and queued input. When the provider disconnected
first, ACP held the interrupted turn and queue. A new request used only
completed history and an old approval could not authorize a file write.

In two Linux runs per setting, each with seven new chats and one short
turn per chat, `strace` counted 101 sync calls on the daemon's WAL with
`FULL` and one with `NORMAL` per run. This measures sync requests during
the workload. Battery life and physical disk writes were not measured.

## Phase 6 host rollback

Set `SHEPRD_DISABLE_LUMEN=1` (legacy `SHEPRD_DISABLE_MOLTIS=1`) in the environment of the helper on the
machine running the chat. Restart a launcher or daemon that inherited
its environment before the change. A fresh helper excludes Lumen from
both inventory formats, refuses chat starts and resumes before taking
the prompt, and blocks provider commands and private worker startup.
Already running processes continue. Set the switch separately on SSH
hosts. Removing the variable and restarting restores the previous
configuration. Anyone able to change the environment can override it.

From Sheprd run `cargo test --locked -p sheprd-acp --features lumen-local
--test host_rollback`. On Linux, `python3 scripts/test-provider-keyring.py
target/debug/sheprd-acp` checks that a stale sign-out during rollback
leaves both profiles usable with their original credentials and revisions.
The packaging test checks rollback and restoration with the legacy switch.
Helpers advertising `lumen` must also honor `SHEPRD_DISABLE_LUMEN`.
The same external agents must remain available through every launch.

## Packaging

From the [Simple checkout](#integration-prerequisites), run
`python3 -B scripts/release/check_moltis.py --pins` before packaging.
Stop if the check is missing or fails. Export `MOONFRAME_REQUIRE_LUMEN=1`
when packaging Simple with Lumen.
The older `MOONFRAME_REQUIRE_MOLTIS=1` flag still enables the same checks.
`scripts/bundle-app.sh` checks that the staged Models page, chat settings
and embedded helper agree. It requires an empty Simple provider profile,
custom endpoints and Codex login support. `scripts/release/package-apps.sh`
also requires one immutable Git revision for the Sheprd client and protocol
in the manifest and lockfile. It rejects local development patches.
Existing builds without the flag can still ship an older helper.

The Phase 5 Linux development archive passed checksum and startup checks
after relocation. Simple ran the embedded worker for both SSE and Responses
WebSocket. The same helper passed the headless suite, both OpenSSH fixtures
on loopback and the disposable Linux keyring checks. Sheprd launched a tab
through an isolated daemon. Both apps preserved drafts on reconnect and
kept external agents available with an older helper.

For a new archive, set `SHEPRD_ACP_TEST_HELPER` to the absolute path of
the relocated helper and run `cargo test --locked -p sheprd-acp --features
lumen --test moltis` from the matching Sheprd checkout. Record the source
revisions, helper checksum, command and skipped cases. Verify streaming,
denial, cancellation and restart individually before claiming coverage.

On resume, clients must return the exact option ID offered for each
approval. A delayed answer from a previous worker cannot authorize a new
write. Replacing credentials at the same endpoint requires fresh consent
before transferring history. Upgrading a session interrupted during a
follow-up preserved the last checkpoint without resending the request.
Check the workspace before retrying a tool that may have run before
the checkpoint.

From Sheprd run `python3 scripts/test-moltis-backpressure.py /path/to/sheprd-acp`.
With a paused reader on a 4 KiB pipe the earlier helper delivered only
1,046 of 4,097 chunks. The Phase 5 helper delivered all text and reasoning
in order. It limits pending streaming writes to 16 and reserves room for
1,024 control frames. In the cancellation case the provider connection
closed before the reader resumed. The next turn succeeded without replay.

Before release, align the Moonkit harness revisions in Sheprd and Moltis
and repeat the parity fixtures. Update the [revision table](#integration-prerequisites)
with the tested commits. Pin Moonframe's Sheprd client and chat protocol
together and bundle the matching helper. Older protocols cannot decode
Moltis in a thread snapshot.

Release work includes real remote hosts, full tool and subagent parity,
live sign-in, keyrings beyond Linux, production weights and GPU testing,
and release builds on physical displays with background tabs. Keep the
new runner opt-in until these checks pass.

## Chat memory on Linux

From the Sheprd checkout run
`python3 scripts/bench_moltis_memory.py target/debug/sheprd-acp "$(command -v codex)" --chats 4`.
The fixture drives the same helper and loopback Responses server in
separate disposable profiles. It checks the first fragment while the
response is held open and requires the final text after releasing it.
It rejects swapped samples. Each process contributes its proportional
share of resident memory (PSS), including executable pages.

The median per open chat across three runs with four chats and three
turns each was 26.48 MiB for Moltis and 95.73 MiB for Codex 0.180.0.
Anonymous PSS was 11.75 and 48.06 MiB respectively. The Moltis worker
releases unused allocations after a turn and starts the thread and rail
MCP servers only for approved calls. Other MCP servers still perform
discovery. These results cover a Linux development helper with synthetic
text replies, excluding GUI memory, tool execution and model weights.

Repeating the same three runs with the Phase 4 `moltis-local` helper
and no loaded weights gave 28.71 versus 104.30 MiB per chat (72.5% less).
Anonymous PSS was 12.11 versus 49.23 MiB. A single open chat had 75.00
versus 262.94 MiB after three turns. Compare the two agents within each
run because the amount of shared code resident on this host varies.

The Phase 5 helper under the same conditions used 28.47 MiB per chat
versus 100.04 MiB for Codex (71.5% less). Anonymous PSS was 12.14 versus
48.63 MiB. After three turns with only one chat open, total PSS was
73.63 versus 249.12 MiB.

For a longer single-chat case, add `--chats 1 --turns 12 --words 4096`
to the benchmark in place of `--chats 4`. The first Phase 6 helper with
host rollback used 75.02 MiB while streaming the twelfth turn and 73.42
MiB after it finished. Codex used 260.50 and 260.08 MiB respectively.
These are medians across three runs. Synthetic repeated words exercise
retention of longer transcripts. No model weights were loaded.

With turn recovery enabled, the Linux `moltis` development helper used
27.86 MiB per chat versus 102.22 MiB for Codex (72.7% less). Anonymous
PSS was 11.77 versus 47.87 MiB. These are medians for four open chats,
three turns and three runs. This measures the ACP process trees, excluding
the shared daemon, windows and model weights.

## Streaming on screen

The [first-paint benchmark](https://github.com/moonframehq/moonframe/blob/8397ebd503dc4d684b1e23751c2f6c6a03f842d5/crates/moonframe-app/tests/first_paint/README.md)
holds the stream open until the first word is visible, then repeats that
check after an approved file read. Both apps passed five turns. Each
unmapped window submitted zero frames during two seconds of streaming and
showed the accumulated text when restored.

The benchmark also accepts a [standalone Linux Simple bundle](https://github.com/moonframehq/moonframe/blob/8397ebd503dc4d684b1e23751c2f6c6a03f842d5/crates/moonframe-app/tests/first_paint/README.md#standalone-simple-on-linux).
One gated turn per transport passed with each of the Phase 3 and Phase 4
development bundles. Both SSE and Responses WebSocket showed text before
and after an approved read, cancelled the next request, and recovered.
The test checks the running worker against the embedded helper while the
request is open. It gives the GUI no profile override or working helper on
the test PATH. Repeat this on the actual release archive after pinning.

The relocated Phase 5 Simple bundle passed five turns per transport.
The following medians measure from a loopback write to visible text in
Xvfb, including screen readback. Cancellation is one sample per transport.
Each window submitted zero frames during two seconds of streaming while
unmapped and showed the accumulated text when restored.

| Phase 5 | Before tool | After tool | Escape to close |
| --- | ---: | ---: | ---: |
| SSE | 24.3 ms | 22.9 ms | 14.1 ms |
| Responses WebSocket | 17.9 ms | 19.0 ms | 14.4 ms |

These are development builds on a shared host. During concurrent builds
and tests, the initial single-turn probes took over 150 ms to show the
first text on both transports. Treat the five-turn results as a functional
baseline under lighter load.

Simple used to wait for a 250 ms chat tick. The first change to a shown
transcript now wakes the provider. Further changes within 16 ms share
an update, with no extra timer when idle. Back-to-back development builds
on the same Linux machine with Xvfb and Mesa software rendering gave these
median times from the server writing a delta to the first matching pixels.

| Simple, five turns | Original | With wake |
| --- | ---: | ---: |
| Before tool approval | 151.3 ms | 16.8 ms |
| After the file read | 117.6 ms | 21.0 ms |

One Escape-to-stream-closure sample took 13.9 ms before and 17.1 ms after.
These measurements include screen readback and exclude model generation.
They cannot establish physical display latency or a 120 Hz frame budget.

## Why this boundary

Simple's [chat launcher](../crates/moonframe-chat/src/program.rs) already runs
`sheprd-acp`. Its [picker](../crates/moonframe-chat/src/offers.rs) reads
`agents --json` and remembers session options. The [release script](../scripts/release/sheprd-acp.sh)
fetches the binary. The [one-shot ACP provider](../crates/moonframe-acp/src/lib.rs)
serves a different use case. Implement chat once. Keep the shared Rust API
usable directly by other Moonframe apps, and expose the same ACP worker to
one-shot runs when their stricter permission rules pass tests.

[Moonkit's plan](https://github.com/moonframehq/moonkit/blob/c35bf32/PLAN.md)
excluded model providers because only Moltis ran models. This changes that
assumption. Update the plan when starting the extraction. Keep
`moonkit-agents` for coding agent identity and launch metadata. A model
endpoint is a setting of the new agent, never a separate installed agent.

The original proposal used the following source snapshots. Paths below
are relative to each repository's `crates/` unless noted otherwise.
Use the [integration revisions](#integration-prerequisites) for validation.

- [Moltis 81e2eba2](https://github.com/moltis-org/moltis/tree/81e2eba28661a55541b0d40347fa0e8a05a15a70/crates)
- [Moonkit c35bf32](https://github.com/moonframehq/moonkit/tree/c35bf32/crates)
- [Sheprd 1898a67ef4](https://github.com/sheprd-labs/sheprd/tree/1898a67ef4/crates)
- [Moonframe e0358d453](https://github.com/moonframehq/moonframe/tree/e0358d453/crates)

## What moves

Proposed crate names. Each row depends only on lower-level contracts or
adapters explicitly listed here. Moltis remains a consumer throughout.

| Moonkit crate | Source and responsibility |
| --- | --- |
| `moonkit-llm` | `agents/src/model/`, provider-facing parts of `config/src/schema/{providers,agents,chat}.rs`. Typed messages, parts, options, attempts, events, errors, capabilities, model IDs and usage. No network, runtime, UI or database. |
| `moonkit-providers` | `providers/src/` over the LLM contracts. Wire clients, catalogs, discovery, transport selection and provider-specific auth. Inject HTTP configuration, credential access and diagnostics. Gate heavy backends separately. |
| `moonkit-provider-setup` | `provider-setup/src/`, provider OAuth flows from `oauth/src/`, `chat/src/models.rs`, and local setup from `gateway/src/local_llm_setup/`. Typed commands, progress, validation, registry snapshots, credential lifecycle and model management over providers. Keep reusable OAuth primitives below both clients to avoid a cycle. |
| `moonkit-harness` | `agents/src/runner/`, `provider_chain.rs`, tool and prompt helpers, and portable behavior from `chat/src/`. Depends on LLM contracts. Receives resolved providers, session history, context, allowed tools, approval, cancellation, hook and event interfaces from the host. |

Split the model trait out first. Today `providers` imports `agents`, which
imports Moltis sessions, skills, config and observability. Keep the trait in
the contracts crate with a runtime-neutral stream. Move provider-specific
configuration out of global reads. Supply the runtime, clock, paths, secrets,
session persistence, network policy and tracing from the host. Keep Rust 1.91
and Moonkit's dependency checks, including a runtime-free contract check.
Retain upstream notices and tests. Split oversized source by responsibility.

## One route for a chat

1. Add a built-in agent ID (`lumen`, legacy alias `moltis`) to the active
   `sheprd-chat-protocol/src/agents.rs` catalog. Coordinate with Moonkit
   catalog adoption so one table drives the list. Give it a built-in launch
   kind, no PATH search, package install or dependency on the Moltis gateway.
   Advertise support separately from whether a provider is configured.
2. Have `sheprd-acp/src/agents.rs` start a private stdio worker mode of
   the same executable. Reuse the ACP path in `sheprd-acp/src/harness.rs`.
   This fits its process, pipes, cancellation and exit handling. Prevent a
   recursive chat launch. Keep the protocol adapter outside the model crates.
   Moltis's `acp/src/{agent,backend}.rs` has useful session and update tests,
   but its text-only prompt conversion would lose attachments. Support typed
   media, model/config changes, tools, permissions, usage, load and cancellation.
3. The worker calls the shared runner. Map answer deltas, separate thought
   updates, progress, tool IDs/status/results, approvals, retries, subagents,
   usage and stop reason into the existing session. Add versioned extensions
   only for missing fields. Keep provider continuation metadata in private
   session state so reload works even when the visible transcript omits it.
   Preserve switching, handoff, rewind, queued messages, steering and reconnect.
4. Bind the runner to the host's tool set. Provide file read/edit/search,
   command/process and sandbox operations for a clean installation with no
   external coding agent. Connect existing MCP tools, memory, skills, prompts,
   attachments and delegation. Inventory each Moltis built-in against an
   equivalent host implementation or a portable adapter. Check permissions
   before dispatch, including for children and repaired calls. Never grant
   broader access because a preset or model asked for it.
5. Keep chat history and workspace policy in Sheprd/Simple. Moltis keeps its
   own stores, channels, gateway, web UI and integrations. Its adapters must
   continue to support the same hooks, tools and delivery behavior. Do not
   require the gateway, a second transcript database or a second copy of the
   runner in Simple. Share local model weights across workers through a
   host-scoped inference service with idle unload.

## Settings and sign-in

**Moonkit owns what settings mean. The execution host owns the account.
Each app owns its screen.** The proposed default is separate profiles for
Sheprd and Simple. Allow intentional reuse of a host profile by explicit
grant. Do not implicitly copy keys across apps, workspaces or machines.

Extend Sheprd's `sheprd-client/src/agent_manage/` pattern with a versioned
provider management API, usable before any chat exists. Run setup where the
chat runs. Local clients can invoke a helper over private pipes. Remote
clients use the authenticated host control connection with an explicit
manage-providers permission. Use the same service for first-run and settings.

- **Providers** lists supported, configured, detected, disabled and unavailable
  entries with source, endpoint, account hint, readiness and recovery action.
  Offer Add, Edit, Test, Enable, Disable, Sign out and Remove. Preserve the
  configured order and show the selected host and profile.
- **Connect** offers preset or custom endpoint, alias, wire protocol, transport,
  optional key where supported, key source help, browser callback, paste-back
  or device code as appropriate. Show waiting, expiry, cancellation, retry,
  validation progress and actionable error. Offer detected credentials for
  explicit import. Test a draft before committing it. A failed edit keeps
  the working connection. Changing origin requires fresh authorization.
- **Models** first shows cached, configured and advertised choices. Offer
  manual IDs, refresh, test one and Detect supported with progress and cancel.
  Explain when probing can send billable requests. Show supported, untested,
  unsupported with reason, temporarily limited, and user-disabled distinctly.
  Keep model visibility, favorites/order, defaults, fallback order, reasoning,
  tool policy, context overrides and auxiliary models editable. Offer local
  hardware guidance, download progress and model lifecycle controls.
- **Chat** offers the built-in agent even on a clean install. If unconfigured,
  open setup and return to the draft. Publish model options before the first
  session, then refresh on changes. Select by host/profile, provider instance,
  raw model ID and reasoning setting. Keep identical IDs at two endpoints
  distinct. Apply defaults to new chats and explicit switches at a turn
  boundary. Never silently redirect an existing chat to a new endpoint.
- **Sheprd UI** adds a Models page alongside
  `sheprd-gpui/src/settings_window/pages/chat/agents.rs` and reuses chat
  sign-in components. Expose the same safe status and actions to paired
  clients through host controls. A browser on a phone cannot use the
  desktop's loopback callback directly. Offer supported device or paste-back
  flows and a clear host-only action otherwise.
- **Simple UI** adds a guarded Models page beside
  `apps/simple/mods/settings-chats/` and a native management adapter next to
  `moonframe-chat/src/setup.rs`. Reuse `agent-setup`, `sign-in` and
  `chat-settings`. Keep reusable native controls in Moonframe. Luau receives
  redacted snapshots and opaque operation IDs. Restrict mutations to trusted
  settings callers. Never expose the service as a general agent tool.

Use host credential storage (`sheprd-credentials`, Moonframe's secrets
capability, or Moltis's store). Keep raw keys, codes and refreshed tokens out
of command lines, general environment propagation, chat logs, telemetry,
published app state and synced preferences. Use a private scoped broker for
worker access. Bind credentials to the approved destination, reject unsafe
redirects, and enforce the execution host's network policy while supporting
explicit local endpoints. Serialize refresh per account across chats. Version
writes and discard stale validation, discovery and refresh results after
edit, sign-out or cancellation. A disconnected client must not leave a
pending approval or login usable forever.

## Parity checklist

Use the Moltis implementation as the reference. Start with fixtures for
each row, record the owning crate and consumer test, and require an explicit
disposition for every difference before enabling the agent by default.

### Providers and setup

- [ ] Cover every config ID and alias in `config/src/schema/providers.rs`.
  Built-ins and compatible services include `anthropic`, `openai`, `gemini`,
  `deepseek`, `groq`, `xai`, `mistral`, `fireworks`, `openrouter`, `cerebras`,
  `minimax`, `moonshot`, `zai`, `zai-code`, `nearai`, `venice`, `deepinfra`,
  `alibaba-coding`, `opencode-zen`, `openai-codex`, `github-copilot`, `kimi-code`,
  `ollama`, `lmstudio`, `local-llm` and its alias `local`. Include arbitrary
  custom OpenAI-compatible endpoints. DeepInfra and Alibaba Coding appear in
  the runtime catalog but are absent from `provider-setup/src/known_providers.rs`.
  Generate setup and registry checks from one descriptor table. Preserve
  config-only entries, aliases, feature gates and custom URL deduplication.
- [ ] Preserve key/config/environment precedence, explicit overrides, OAuth
  discovery and import, PKCE/state, callback and device flows, expiry,
  refresh, rotation, removal and recovery. Port the actual Codex, Copilot and
  Kimi paths. `agents/src/auth_profiles.rs::refresh_if_needed` is a stub.
- [ ] Preserve provider-specific request formatting, headers, API versions,
  cache retention, strict schemas, retries, proxy configuration, Responses
  and Chat Completions, Anthropic Messages, SSE, WebSocket pooling and auto
  fallback, genai and async-openai paths, multimodal inputs and image output.
- [ ] Preserve static fallback catalogs, live discovery, filtering, aliases,
  preferred/allowed/legacy models, reasoning variants, manual overrides,
  metadata and context/tool/vision capability inference. Port
  `chat/src/models.rs` for actual availability checks, global and provider
  concurrency limits, timeouts, rate-limit backoff, cancellation, progress,
  unsupported reasons, enable/disable and re-test. Listing is insufficient
  evidence that a model works.
- [ ] Cover both `providers/src/local_gguf/` and `local_llm/`, plus the
  gateway lifecycle code. Include system/backend detection, recommended and
  custom models, Hugging Face search, cache, download, remove, load, unload,
  idle timeout, templates, tool grammar and output parsing. Test platform
  support separately for CPU, Metal, CUDA, Vulkan and MLX where available.

### Turns and sessions

- [ ] Port both tool and plain chat paths from `chat/src/run_with_tools.rs`
  and `chat/src/streaming.rs`, the streaming and non-streaming runners, and
  tracked provider attempts. Preserve reasoning, progress vs final text,
  response cleanup, tool metadata such as thought signatures, usage including
  cache reads/writes, provider diagnostics with bounded redaction, timing,
  metrics, hook order and failure reporting.
- [ ] Keep native/text/auto/off modes, full and lazy tools, tool choice,
  active subsets, schema normalization, fragmented arguments, JSON repair,
  XML recovery, rejected calls, parallel execution with ordered results,
  loop intervention, iteration and time limits, auto-continue, truncation,
  image results, permission prompts and subagent lifecycle.
- [ ] Preserve provider chain ordering, circuit breakers, actual fallback
  identity, retry-after, transient vs quota/auth/context errors, empty stream
  handling, compaction and recovery. Recheck capability and data-sharing
  policy on fallback. Keep fallback destinations explicitly configurable.
- [ ] Preserve presets, identity, system instructions, skills, workspace and
  memory injection, frozen/live memory, silent pre-compaction writes,
  public/private tool visibility, MCP/WASM provenance, sandbox and session
  scope, input queues, mid-turn steering, title and vision routing. Keep
  tool-result pruning, budget and head/tail rules plus deterministic,
  recency-preserving, structured and LLM-replacement compaction.
- [ ] Audit `tools/src/` and host wiring for each exposed tool, including
  checkpoints, sessions, spawning, tasks, browser, web, media, scheduled
  work and nodes. Track host-specific implementations separately. Exercise
  policy denial, timeout, restart and cancellation as well as success.
  A missing equivalent stays an open parity item.

### Tool coverage in the built-in worker

Audit the [gateway registrations](https://github.com/moltis-org/moltis/blob/81e2eba28661a55541b0d40347fa0e8a05a15a70/crates/gateway/src/server/prepare_core/post_state.rs)
as well as the [tool implementations](https://github.com/moltis-org/moltis/tree/81e2eba28661a55541b0d40347fa0e8a05a15a70/crates/tools/src).
Several depend on gateway services or appear only when configured. An
approved MCP call can extend coverage. Count it only after a specific
server and policy have passed the same behavior and denial tests.

| Moltis capability | Sheprd and Simple status or required work |
| --- | --- |
| Read, Write, Edit, MultiEdit, Glob, Grep | Workspace reads with line ranges, create-only writes, unique edits, atomic ordered replacements within one file, directory listing, glob, literal and regex search. Compare size limits and ignored paths against Moltis. |
| exec, process, sandbox packages | Each shell call needs approval. Requires Linux Bubblewrap, user namespaces and seccomp. Persistent process control, package policy and other platforms remain open. |
| spawn_agent, spawn_status, spawn_list, spawn_result, cancel_spawn | Approved foreground children have bounded depth, concurrency and budgets. Individual cancellation leaves siblings running. The separate spawn_background tool runs within the worker lifetime. Jobs cannot continue after worker exit. |
| session_state, sessions_create, sessions_delete, sessions_list, sessions_history, sessions_search, sessions_send, branch_session | Chat resume covers the active thread. Cross-session access needs an explicit grant for each source and destination. |
| checkpoints_list, checkpoint_restore, task_list | Internal recovery checkpoints do not expose model-directed restore or a persistent task list. |
| codebase_peek, codebase_search, codebase_status | File search is available. The project-aware code index still needs a host adapter. |
| read_skill, create_skill, write_skill_files, patch_skill, update_skill, delete_skill | Open. Verify discovery and authorization for each mutation, including its effect on future sessions. |
| memory_search, memory_get, memory_save, memory_delete, memory_forget | Open. Moltis also overrides memory tools in `chat/src/memory_tools.rs`. The worker keeps private memory extraction disabled. |
| calc, WASM components | Open. Verify arithmetic limits separately from component registration, provenance and runtime limits. |
| mcp_list, mcp_add, mcp_remove, mcp_status, mcp_restart | The worker consumes host-supplied stdio tools. Server management and restart remain separate capabilities. |
| browser, web_fetch, web_search, firecrawl_scrape, cron, webhook | Require host services, destination and schedule approval, cancellation and persistence tests. |
| nodes_list, nodes_describe, nodes_select, virtual_mac | Require host and guest isolation. An SSH profile grant covers provider management only. |
| generate_image, send_document, send_image, get_user_location, show_map | Verify permissions and recipient identity per operation. A provider's image support alone does not authorize sending an attachment. |
| speak, transcribe, voice_call, send_message, update_channel_settings | Preserve configured channels in Moltis. The worker still needs destination and account checks. |
| teams_search_messages, teams_read_message, teams_member_info, teams_pin_message, teams_edit_message | Require a configured Teams host and distinct permissions for reads, edits and pins. |
| connectors, gmail_connector, himalaya_connector, caldav, home_assistant | Explicit account selection and scoped host adapters remain open for the built-in worker. |

## Streaming is a release condition

The [provider contract](https://github.com/moltis-org/moltis/blob/81e2eba28661a55541b0d40347fa0e8a05a15a70/crates/providers/src/contract.rs)
checks completion and event semantics. The [desktop fixture](#streaming-on-screen)
covers local SSE and Responses WebSocket with tools. Extend that coverage
to the remaining cases below.

1. A mock endpoint sends a first text fragment and **withholds the rest
   until the client observes that fragment**. Assert a transcript update
   and a rendered frame before releasing the response. Run with and without
   tools in both apps, over SSE and WebSocket, locally and through remote
   chat. Verify the request enables streaming and actually carries tool
   schemas. The default `stream_with_tools` can ignore them.
2. Split UTF-8, reasoning tags and JSON across chunks. Interleave sparse tool
   indices. Never execute a partial call. Check approval, rejection, ordered
   results, post-tool text, exact final text once and accurate per-attempt
   usage. A provider completion ends one model call, not necessarily the turn.
3. Inject a stall, early EOF, 429, bad key, disconnect and cancellation
   before and after output and during a tool. Before output allow eligible
   failover. After output show interruption or an explicit new attempt.
   Never concatenate retries, replay side effects or mark truncation as
   success. Emit exactly one terminal turn outcome and release all resources.
4. Report verified streaming, unknown, or buffered behavior honestly. A
   single short answer cannot prove buffering. Keep explicit non-streaming
   completion for background work. Never animate an already complete reply
   to simulate streaming.
5. Measure request to first delta, delta to first paint, tool latency,
   throughput, queue depth, memory and dropped frames. Deliver the first
   update immediately, coalesce later paints under load, bound queues and
   flush on boundaries. No main-thread I/O, redraws for hidden chats or
   idle polling. Compare identical fixtures back to back on the same machine
   and report frame times against 8.33 ms. Benchmark startup and binary size
   with and without local inference.

## Delivery order and rollback

1. **Reference tests in Moltis.** Pin the source, inventory registered
   providers, settings fields, actions, events, hooks and tools from code.
   Capture sanitized request/response and turn fixtures. Reuse
   `providers/tests/`, runner tests and `web/ui/e2e/specs/providers.spec.js`.
   Add the withheld-response test before moving code. Compare membership
   and behavior instead of fixed counts. Reconcile upstream changes at cutover.
2. **First vertical slice.** Extract contracts and one custom compatible
   endpoint with a key, model discovery, one approved tool and a streamed
   reply. Switch Moltis through re-exports. Run the same fixture through a
   feature-gated Sheprd worker and both real chat views. This proves the
   boundary before porting every backend.
3. **Complete Moonkit and Moltis together.** Move the remaining transports,
   auth, setup, local inference, runner and session policies in reviewable
   groups. Run old and new code against identical fixtures offline. Use
   opt-in live tests per provider and platform. Delete each replaced Moltis
   implementation after its adapter passes. Never shadow real tool calls.
4. **Finish Sheprd.** Land the management API, credentials, native settings,
   built-in catalog, tool hosts, remote support and session persistence.
   Test clean install, two simultaneous chats, stale edits, token expiration,
   profile isolation, old clients, relaunch and handoff.
5. **Finish Simple.** Update the pinned chat protocol and client together
   with the bundled `sheprd-acp`. Test older binaries and remote hosts by
   negotiating capabilities and hiding unsupported actions. Verify first-run,
   settings, model picker, login, tools, reconnect, cancel and restart with
   the packaged app. Include real light and dark screenshots for both UIs.
6. **Release only after parity review.** Run Moonkit boundary and MSRV checks,
   Moltis regression suites and the same end-to-end matrix in both clients.
   Keep a per-host feature switch. Rolling back hides new starts, preserves
   accounts and history, and leaves external agents usable. Never silently
   switch an existing conversation to another provider.
