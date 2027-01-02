# Lumen roadmap

**Status** · Proposed implementation plan. The product name is **Lumen**.
Ship `lumen` and `lm` as two names for the same executable. The paths,
interfaces and release gates below are proposals for the implementation
spaces. An unchecked box means the standalone experience still needs proof.

Lumen is for people who want a coding agent in a terminal, in a pipeline,
or in Sheprd and Simple. They can choose a provider, use a local model,
review tool calls, interrupt work and come back after a restart. A standalone
install works on a clean machine without either desktop app, an existing
agent installation or a running daemon.

The [preview at `d1e3c241`](https://github.com/moonframehq/moonframe/tree/d1e3c241c614655a4e3f01d7f5a8e4486b8e098f/apps/lumen)
builds `lm`. Its terminal uses fixtures. The optional `headless` feature
can send text to a Responses endpoint and keep history in memory until
EOF. Login, tool approval and persistent resume below are release goals.

## The first ten minutes

```sh
lm login
lm models
lm
lm "Find the parser bug, show me the diff and run the focused tests"
lm -c
lm --resume
git diff | lm -p "Review this patch for regressions"
lm -p --json "Summarize this checkout" > events.jsonl
lm mcp list
lm doctor
```

A new user gets a local or hosted setup choice and sees the selected
destination before sending code. A returning user goes straight to the
composer. A script gets predictable output and an exit status. No command
above should require installing Node, Python or another coding agent for
the core hosted-model experience. Optional model runtimes, MCP servers
and platform sandbox prerequisites must be reported by `doctor`.

## What we can reuse

Read the [built-in integration and parity checklist](moltis-harness.md)
before porting anything. It tracks the integration branches and their test
coverage. Check the actual pinned revisions before claiming a capability.

| Existing component | Reuse | Work for standalone Lumen |
| --- | --- | --- |
| Moonkit `moonkit-llm`, `moonkit-harness` | Turn loop, streaming, retries, tool contracts, cancellation, compaction, child turns | Bind a headless host, approvals and event delivery |
| Moonkit providers, setup and local crates | Transports, catalog, OAuth flows, discovery, GGUF and MLX support | Own profiles, key storage, downloads, lifecycle and CLI controls |
| Moonkit `moonkit-lumen` | ACP worker, tools, journals, consent, jobs, provider service and stdio MCP | Separate the session driver from ACP and supply a standalone platform and profile |
| Sheprd ACP and Moonframe chat | Interactive permissions, reconnect, desktop drafts, model selection | Keep native integrations and support explicit handoff |
| Moltis gateway | Upstream behavior and opt-in Moonkit integration | Run compatibility fixtures and keep Moltis identity and policy intact |
| Sheprd `scripts/eval_harness.py` | Isolated agents, synthetic provider, resource sampling and graded tasks | Add a direct standalone runner, PTY checks and reproducible release comparisons |

### Proposed code boundaries

- **Moonkit** owns reusable model and runner contracts. Follow its
  [crate rules](https://github.com/moonframehq/moonkit#what-belongs-here).
  Keep terminal rendering, process launch, storage and runtime ownership
  outside the shared runner. Extract new rules here when two consumers adopt them.
- **Moonkit's `crates/moonkit-lumen`** is the shared non-UI host, extracted
  from `sheprd-acp` in
  [Moonkit #19](https://github.com/moonframehq/moonkit/pull/19). It owns the
  ACP worker, sessions, tools and provider management. Its
  [ACP entry point](https://github.com/moonframehq/moonkit/blob/032a011d24b55bec0dabdabdefff7decfa2d3d3e/crates/moonkit-lumen/src/worker.rs#L58-L98)
  owns process stdin and stdout. Expose a session driver that accepts typed
  commands and emits events. Keep framing and stdio in the ACP adapter.
- **Sheprd's [core draft](https://github.com/sheprd-labs/sheprd/pull/3011)**
  supplies the runtime and implements `moonkit_lumen::Platform`
  in [its helper](https://github.com/sheprd-labs/sheprd/blob/dc08f57904f94f95ea21fd5adfaec0d5d0d3c875/crates/sheprd-acp/src/lumen.rs).
  Preserve the existing ACP behavior and feature defaults. Simple talks
  to its bundled helper. Check the [integration revisions](moltis-harness.md#integration-prerequisites)
  before choosing a reference build.
- **Moonframe** builds on the [terminal preview](https://github.com/moonframehq/moonframe/pull/989)
  in `apps/lumen/`. Link the driver in process, install a CLI `Platform`
  for private paths, credentials and child processes, and supply the runtime.
  Each front end owns its streams. Only `lm acp` runs the stdio adapter.
  Keep the executable independent of GPUI, Luau, Simple and `sheprd-acp`.
- **Moltis** keeps its own authenticated clients, policy, telemetry and legacy
  fallback path. Avoid routing gateway traffic through a CLI subprocess.

The first architecture check is a dependency tree and a clean build of the
standalone package. If extraction pulls a desktop, daemon or platform service
into the executable, split that adapter before moving more code. Keep old
and new hosts runnable against the same fixtures while migrating. Never
send a second real provider request to compare implementations.

## Parallel implementation board

Use one space and reviewable PR per workstream. The ID is a handoff key.
**Start** means work that can begin against fakes today. **Needs** names
the contracts required before integration. Only A edits shared workspace
lists, lockfiles, public event definitions, CLI registration and CI wiring
during the first wave. Send additions to A. Each owner keeps implementation,
fixtures and tests together. Update this plan through the integration owner
so parallel branches do not append to the same checklist.

Host paths below are relative to `crates/moonkit-lumen/src/` in Moonkit.
Start the CLI work from the preview's nested Cargo workspace. The
`cli/`, `output/`, `terminal/` and `acp/` directories are proposed additions
under `apps/lumen/src/`.

| ID | Owner and write scope | Start | Needs |
| --- | --- | --- | --- |
| A | Integration, manifests and `apps/lumen/src/main.rs` | Scaffold both command names, freeze interfaces and provide fakes | Existing Moonkit pins |
| B | Host `worker.rs`, `worker/host.rs` and `worker/output.rs` | Replay ACP traces and separate the session driver from transport | A |
| C | CLI, `apps/lumen/src/headless.rs`, then `cli/` and `output/` | Capture current print and JSON transcripts before changing the wire format | A, B |
| D | Terminal, `apps/lumen/src/view.rs`, `view/`, `history.rs` and `history/`, then `terminal/` | PTY simulator, composer, scrolling and rendering | A, B |
| E | Host `providers/` and Moonframe `apps/lumen/src/platform.rs` | CLI platform, profile isolation, login and discovery | A, B |
| F | Host `worker/session.rs`, `worker/session/` and `worker/journal.rs` | Storage migrations, crash and concurrency fixtures | A, B |
| G | Host `worker/tools.rs`, `worker/tools/` and `worker/effects.rs` | Workspace, approval and sandbox conformance cases | A, B |
| H | Host `worker/mcp.rs` | Fake stdio and HTTP servers, config import and discovery | E, G |
| I | Host `context.rs` and `project.rs` | Instructions, skills, prompts, hooks and imports | E, G |
| J | Host `worker/children.rs`, `worker/jobs.rs` and `worker/jobs/` | Child limits, cancellation, compaction and replay fixtures | F, G, I |
| K | Host `local_models/` and `providers/local/` | Synthetic weights, cache and hardware matrix | E, F |
| L | ACP, `apps/lumen/src/acp/` and app-specific integration PRs | Protocol fixtures, older helpers and handoff matrix | B, E, F, G |
| M | Evaluation, Sheprd `scripts/harness_eval/` and CLI test drivers | Freeze workloads, baseline and result schema | C, D, L |
| N | Release, packaging, documentation and `website/site/lumen/` | Install matrix, clean-machine tests and documentation outline | A, M |

**First parallel batch** · A publishes the scaffold and fixture revision.
B keeps the existing ACP worker as the parity reference. E owns profile
policy and F wires it into session creation. K owns local inference within
E's provider tree. Other owners implement against recorded inputs
until A lands the shared types. C and D use the fake host immediately.
H through N can build test cases and adapters without waiting for a live key.

**Handoff per space** · Report the branch and commit, owned files, public
API changes, tests and commands, measured performance changes, known gaps
and which consumers can start. Pin shared dependencies by immutable revision
in dependency order. A integrates Moonkit first when changed, then Sheprd,
then Moonframe. Moltis validates Moonkit independently. Keep local path
patches and personal configuration out of published manifests.

## A and B · Contracts to freeze first

- [ ] Agree on one versioned session handle scoped to profile, canonical
  workspace and session ID. Use distinct read-only and writable handles.
  Rotate the writer generation at handoff. Pause a queued write and an
  approval answer, transfer ownership, then release both. Assert that the
  old generation changes neither the file nor the checkpoint and that the
  new writer can proceed. Model attach, resume, fork and new session as
  distinct commands. A missing or incompatible checkpoint must leave the
  original session untouched.
- [ ] Define typed commands for prompt, steer, queue, cancel, answer approval,
  choose model, compact, detach and close. Correlate commands, turns, tool
  calls, child jobs and approval IDs. Reject stale answers after reconnect.
- [ ] Deliver ordered events for start, visible text delta, tool request,
  approval, progress, result, usage, checkpoint, interruption and completion.
  Emit one terminal outcome per turn. Progress snapshots cannot duplicate
  text. Private reasoning and provider continuation data stay out of public
  events, exports, logs and cross-provider history.
- [ ] Reuse Moonkit's host interfaces. Keep buffers bounded. Flush the first
  visible fragment immediately, drain queued text before tools or completion,
  and propagate cancellation through a stalled writer. Never wait for disk,
  a model or a child process on the terminal input or paint path.
- [ ] Supply golden traces for plain and tool turns, denial, cancellation,
  disconnect after partial output, context overflow, ambiguous delivery,
  missing credentials and resume. Run the same traces against the reference
  ACP worker, the new adapter and the driver directly.

**First vertical slice** · From an empty HOME, use the scripted provider,
send via `lm`, see the first fragment before the tail is released, approve
one file read, finish, exit and resume via `lumen -c`. Verify exactly one
read, paired tool history, no repeated prompt and identical session identity.

## C and D · Command and terminal experience

The [preview protocol](https://github.com/moonframehq/moonframe/tree/d1e3c241c614655a4e3f01d7f5a8e4486b8e098f/apps/lumen#run-without-acp)
prints the final answer in plain mode. In JSON mode it sends deltas and
repeats the full answer in `done.text`. Version the new stream before
removing that field. Replay both formats with a consumer that checks the
answer appears exactly once after reconstruction.

| Interface | Behavior to test |
| --- | --- |
| `lm`, `lm "prompt"` | Interactive composer, with an optional initial message. Never silently choose an account on first use. |
| `-p`, `--print` | One turn, stream visible answer to stdout, diagnostics to stderr, then exit. Treat piped bytes as input data, with a documented size limit. |
| `--json` with print | Versioned JSON Lines, one event per line. Include session, turn, sequence, outcome and reported usage. No ANSI, spinner, secrets or duplicate final text. |
| `-c`, `--continue`, `--resume [ID]` | Continue the most recent eligible session in this workspace, select from a picker, or resume an exact ID. Require an ID when a picker cannot be shown. |
| `--profile`, `--provider`, `--model`, `--reasoning`, `--cwd` | Validate before sending. Disambiguate duplicate model names by destination and reject conflicting flags. |
| `login`, `logout`, `models`, `config`, `doctor` | Setup, inspect effective settings and diagnose missing capabilities without leaking credentials. |
| `sessions`, `mcp`, `skills`, `jobs`, `acp` | Manage stored work and integrations or run the ACP server on stdio. |
| `--help`, `--version`, `completions` | Fast offline paths without initializing a provider, model, MCP server or database. |

- [ ] Define exit statuses and document them in help and examples. Proposed
  values are 0 for success, 1 for turn failure, 2 for invalid invocation,
  3 for setup required, 4 for permission required or denied and 130 for
  interruption. Make a closed pipe stop generation without retrying it.
  Noninteractive input cannot approve a tool. Default to no grants and
  support narrow explicit grants, timeouts, turn limits and spending limits.
- [ ] Support multiline editing, paste, Unicode, history, file completion,
  attachments, prompt recall, keyboard navigation, copy, search and resize.
  Render incremental Markdown, code, tool progress, collapsed output and
  reviewable diffs. Show provider, model, context, usage and jobs. Mark
  missing usage unknown. Label estimated cost with its price source.
- [ ] Add `/help`, `/model`, `/login`, `/resume`, `/fork`, `/compact`,
  `/context`, `/permissions`, `/mcp`, `/skills`, `/jobs` and `/quit`.
  Support queued follow-ups, mid-turn steering and individual job stops.
  Escape or Ctrl-C stops a turn without erasing the draft. Verify terminal
  restoration after errors, suspend, resume and interrupt.
- [ ] Escape untrusted control sequences from models, paths and tools.
  Test narrow terminals, SSH, tmux, no color, screen-reader-friendly plain
  output, slow readers and redirected streams. Idle or hidden views do no
  periodic painting. Capture real terminal sessions for review.

## E and K · Providers, profiles and local models

- [ ] Resolve platform config, data, cache and state directories once. On
  Linux honor XDG overrides. The [worker profile parser](https://github.com/moonframehq/moonkit/blob/032a011d24b55bec0dabdabdefff7decfa2d3d3e/crates/moonkit-lumen/src/worker/session.rs#L30-L36)
  accepts only `sheprd` and `simple`. Add a typed standalone `lumen` profile
  and have the CLI select it on startup. Preserve desktop defaults.
  Document native macOS and Windows locations and a disposable test root.
  Keep secrets in the OS keyring or explicitly selected environment
  references. No plaintext fallback when credential storage is unavailable.
- [ ] Define a versioned `config.toml` and JSON schema for MCP. For ordinary
  settings, resolve defaults, user profile, trusted project, explicit
  environment overrides and flags in that order. `config show --sources`
  explains each effective value with secrets redacted. Project files cannot
  change credentials, grant permissions or redirect a model on their own.
- [ ] Support API keys, Codex PKCE and paste-back, Copilot and Kimi device
  login, refresh races, cancellation, revocation and sign-out. Show the
  destination before importing credentials. Keep profiles and hosts isolated.
  Sharing an existing app profile requires explicit selection and authorization.
- [ ] Generate the model matrix from Moonkit's registry. Cover compatible
  endpoints, discovery, favorites, capability filters, reasoning, context and
  tool overrides, SSE and WebSockets. Separate listing from billable probes.
  Display the actual answering provider. Require consent for ordered fallback,
  history transfer, auxiliary summaries, vision and titles. Reconfirm when an
  endpoint or account changes. No silent cloud fallback from a local model.
- [ ] Exercise approved retry and cooldown paths. A dropped response, partial
  stream or completed action cannot cause automatic whole-turn replay.
  Distinguish a prompt rejected for length from a reply cut off mid-stream.
- [ ] Offer local endpoint configuration plus optional embedded inference.
  Cover hardware recommendations, model search, explicit download consent,
  size and integrity checks, cancellation, cache reuse, load, unload, idle
  eviction and removal. Distinguish unregistering from deleting weights.
  Keep native model libraries out of the default small build. Verify real
  GGUF on CPU and MLX on Apple Silicon separately from synthetic fixtures.

## F and J · Continuity, context and parallel agents

- [ ] Give sessions stable IDs, single-writer protection, search, titles,
  export with redaction, deletion, forks and explicit workspace moves.
  Keep generated answers, drafts, queued prompts, partial text, tool results,
  model selection and job state distinct. Never send a restored draft.
- [ ] Keep SQLite writes asynchronous and batched. Use WAL with NORMAL
  synchronization for ordinary state. Flush on orderly shutdown. Avoid a
  timer or forced disk sync per token. Measure writes and idle wakeups.
  Document the observed loss window for a power cut. Keep the existing
  action journal and review uncertain effects before continuing.
- [ ] Restore through process termination, terminal loss, daemon restart,
  SSH drop, real VM reboot and abrupt VM power loss. Verify the original
  thread, held prompts and paired tools. Never silently replace missing
  state, reuse a stale approval or repeat a request on reconnect.
- [ ] Implement context inspection, pruning, manual and automatic compaction,
  summary previews, private memory controls, opt-in writes and deletion.
  Exclude private reasoning and destination-bound data from summaries.
- [ ] Add named agent presets, bounded foreground and background jobs,
  per-job status and cancellation, quotas, deadlines and explicit result
  collection. Children inherit a subset of parent grants. Start from
  Sheprd's read-only foreground and tool-free background policy. Restart
  interrupted jobs only on an explicit command. Verify one stopped child
  leaves siblings running and its usage is counted once.

## G, H and I · Tools and compatibility

- [ ] Provide workspace-scoped read, list, glob, grep, create, edit and
  atomic multi-edit. Show the exact target, arguments, diff and scope
  before approval. Detect changed files, symlinks, traversal, binary content
  and oversized results. Support dry-run previews, checkpoints and review
  before reverting edits. Never overwrite intervening user changes.
- [ ] Implement read-only and ask-before-write modes, per-call grants,
  limited session rules and revocation. Bind grants to workspace, operation,
  destination and normalized arguments. Recheck after hook rewrites.
  Separate shell execution, persistent edits, network access and external
  tools. Start with the existing disposable offline shell where supported.
  Say when shell edits will be discarded. Fail closed on unsupported hosts.
- [ ] Add `lm mcp add/list/show/test/enable/disable/remove`. Support stdio
  and Streamable HTTP, scoped auth, reconnect, cancellation, bounded
  responses, explicit timeouts, namespaced tools, schema change detection,
  lazy discovery, prompts and resources. Do not spawn every configured
  server on startup. Require fresh approval for changed commands or origins.
- [ ] Add `lm config import --from … --dry-run` with a redacted diff,
  conflict handling, backup and rollback. Parsing or previewing an import
  must never launch a process, contact a server or copy a credential.
  Import only recognized fields and report skipped entries with reasons.
- [ ] Define instruction order, scope, size limits and provenance. Include
  workspace trust, ignore rules, explicit file references and a context
  preview. Treat repository content as untrusted input. Loading a skill
  cannot authorize its scripts. External hooks and extensions need explicit
  installation, bounded execution, revocation and a declared capability set.

| Compatibility target | Fixture required before claiming support |
| --- | --- |
| `AGENTS.md` and optional `CLAUDE.md` | Nested instructions, conflicting directives, deduplication and workspace boundaries |
| Claude `.mcp.json` and Codex MCP TOML | Import both transports, preserve argument boundaries, flag unsupported fields and leave secrets unresolved |
| Agent Skills `SKILL.md`, Pi skills and prompts | Discover metadata lazily, preview expansion, handle name collisions and reject untrusted executable content |
| Pi extensions and other agents' hooks | Publish supported equivalents and explicit gaps. No automatic execution of foreign plugin code. |
| Sheprd and Simple | Old and new helper IDs, existing chats, access grants, approval denial and rollback |
| Moltis | Carry forward the [tool inventory](moltis-harness.md#tool-coverage-in-the-built-in-worker). Classify each capability as built in, verified extension, host-only or missing. |

Web search, browser automation, media, scheduling, remote nodes and account
connectors each need a named owner and a tested adapter before being listed
as supported. An MCP connection by itself proves none of those capabilities.

## L · ACP and desktop handoff

- [ ] Implement `lm acp` on stdio with capability negotiation, new and
  load session, model and mode selection, streaming, tool permissions,
  cancellation and clean EOF. Keep logs off the protocol stream. Test with
  a minimal independent ACP client as well as the app integrations.
- [ ] Keep standalone sessions private by default. Offer explicit transfer
  or attach through the Sheprd backend. Confirm profile, host, workspace
  and model before switching writers. Make concurrent viewers read-only.
  Test terminal to desktop to terminal, including a disconnection halfway.
- [ ] Keep `lumen` as the public agent name and accept legacy `moltis`
  identifiers where required by old helpers and transcripts. Deduplicate
  discovery with both executables installed. Verify SSH host-key changes,
  revoked access, missing helpers, downgrade and restoration without
  falling back to an unintended local provider.

## M · Evidence for parity and performance

Use three separate scorecards. Record failures and skips as well as wins.

1. **Standalone** measures process launch to first usable prompt, first
   visible text in a PTY, cancellation, sustained streaming, idle CPU,
   wakeups, disk writes and full process-tree memory. Include cold, warm,
   large-history and configured-but-unused MCP cases. Measure `lm` directly.
2. **Harness comparison** runs Lumen, Pi, Pi-Bolt, Codex, Claude, OpenCode
   and Vercel Labs fx against the shared scripted provider in a clean Sheprd VM.
   Download tools inside the guest, verify fingerprints, remove host mounts and account settings,
   and disable external networking during measurement. Use the Sheprd
   runner's `--openai-fixture` mode. Identify Claude's Messages adapter.
   Compare the same invocation mode and report ACP overhead separately.
3. **Real model evaluations** need explicit opt-in and a budget. Match
   model revision, reasoning, context, permissions and tool availability.
   Grade exact output, comprehension, correction, interval repair and
   multi-file refactoring. Add a repository bug fix and a recovery task.
   Report success, input, cache, output, reasoning where available, and
   total cost per success including failed attempts. Unknown stays unknown.
   Synthetic tokens check accounting only.

The [terminal preview study](../website/site/lumen/tui/index.html) compares
typing, launch and resident memory across six apps. It compares paging through
the same 10,000 lines and checks Lumen’s scrollback up to one million lines.
All six clients also ran the same three prompts against a local streaming
server. The preview uses a test client without tools or a backend. Its
RSS and warm-cache timings cannot establish the configured agent’s
PSS or cold-start targets.

The [direct comparison](../website/site/lumen/tui/index.html#direct)
adds GitHub Copilot CLI and separates terminal output from native headless
completion. [The live build at `da00fb66`](https://github.com/moonframehq/moonframe/tree/da00fb66cafa394e74a7af9130823cc83b86cb06/apps/lumen#run-without-acp)
runs the same Moonkit turn loop in `lm --chat`, `lm -p` and `lm --headless`.
All three modes accept a scoped workspace. We measured 3,200 turns with
one verified file read each and 3,200 with the same tools available but
unused. The seven-client terminal test includes the live TUI. Per-call
approval, persistent sessions and standalone coding evaluations remain open.

**Proposed release targets** for a hosted-model release build on a documented
Linux reference VM. Use a fresh home on guest disk with normal persistence
enabled for both `lm` and Pi. Measure medians of at least five alternating
runs. Show individual results, startup, turns alone and totals. Record
variability and rerun noisy regressions on the same machine.

| Measure | Target |
| --- | --- |
| Cold launch to usable composer, configured profile | Under 50 ms |
| Settled idle memory, whole process tree | Under 40 MiB PSS |
| Idle for one minute | Under 60 ms of process-tree CPU time in 60 seconds, no periodic repaint or polling |
| 100 scripted turns including startup | Under 300 ms and at least as fast as Pi in the matched comparison |
| Streaming and cancellation | First fragment visible before tail release, no lost fragments under backpressure, no replay after cancellation. With stdout stalled, exit within one second of SIGINT. |

### Optimized ACP measurements

The [seven-agent study][optimized-study] used the Moonkit performance patch
`a0a5ab83` in the Sheprd helper. All [700 chats][optimized-csv] completed
on disk across two Linux VM boots. Lumen finished ahead of Pi-Bolt in
49 of 50 paired rounds on each boot. The [replay archive][optimized-replay]
includes the patch and raw trials.

| Agent | Median startup plus 100 turns | Idle PSS | Tools offered |
| --- | ---: | ---: | ---: |
| Lumen | 585 ms | 31.1 MiB | 23 |
| Pi-Bolt | 941 ms | 75.9 MiB | 6 |
| Pi | 1,089 ms | 156.4 MiB | 4 |
| Claude Code | 1,520 ms | 175.5 MiB | 13 |
| fx | 2,058 ms | 47.6 MiB | 16 |
| Codex | 3,779 ms | 214.7 MiB | 13 |
| OpenCode | 5,033 ms | 524.4 MiB | 10 |

[Tool counts][inventory] come from the first provider request in separate
probes. Agents can group operations under one entry. No tools ran during
timing. Scripted replies measure harness overhead, excluding live inference
and terminal rendering.

A [separate experiment][matched-csv] ran 40 rounds with five configurations
on the same two boots. The six-tool Lumen build offered the same operations
as Pi-Bolt (read, write, edit, shell, grep and find). Implementations and
descriptions differ. With six tools, Lumen took 521 ms versus 950 ms for
Pi-Bolt. With tools off, the medians were 502 ms and 941 ms respectively.
Lumen won all 40 pairs in each comparison. The [replay package][matched-replay]
also includes the full Lumen control, which took 579 ms in this experiment.

[optimized-study]: https://github.com/moonframehq/moonframe/blob/56061a2bb920c224ae9afc741ccab85aeeb99e4d/docs/lumen/benchmark.png
[optimized-csv]: https://github.com/moonframehq/moonframe/blob/56061a2bb920c224ae9afc741ccab85aeeb99e4d/website/site/lumen/study/runs.csv
[optimized-replay]: https://github.com/moonframehq/moonframe/blob/56061a2bb920c224ae9afc741ccab85aeeb99e4d/website/site/lumen/study/replay.zip
[inventory]: https://github.com/moonframehq/moonframe/blob/56061a2bb920c224ae9afc741ccab85aeeb99e4d/website/site/lumen/tools/catalog.json
[matched-csv]: https://github.com/moonframehq/moonframe/blob/56061a2bb920c224ae9afc741ccab85aeeb99e4d/website/site/lumen/tools/runs.csv
[matched-replay]: https://github.com/moonframehq/moonframe/blob/56061a2bb920c224ae9afc741ccab85aeeb99e4d/website/site/lumen/tools/replay.zip

### Historical ACP measurements

Agent columns show median milliseconds for startup and 100 scripted turns.
Compare agents within a row. The studies used different storage or
run schedules. Measure the standalone executable separately against the
release targets above.

| Agents | Storage | Runs per agent | Lumen | Pi | Pi-Bolt | fx | Evidence |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| Six | RAM | 5 | 315 | 901 | — | 2,047 | [CSV][ram-csv] · [Replay script][ram-replay] |
| Six | Disk | 100 | 740 | 838 | — | 2,049 | [CSV][six-csv] · [Replay archive][six-replay] · [Chart][six-chart] |
| Seven | Disk | 100 | 973 | 1,064 | 946 | 2,057 | [CSV][seven-csv] · [Replay archive][seven-replay] · [Study][seven-study] |

[ram-csv]: https://github.com/moonframehq/moonframe/blob/2b4519e7f50467528977340829c02f97b8b13c8d/website/site/lumen/runs.csv
[ram-replay]: https://github.com/moonframehq/moonframe/blob/2b4519e7f50467528977340829c02f97b8b13c8d/website/site/lumen/replay.py
[six-csv]: https://github.com/moonframehq/moonframe/blob/2b4519e7f50467528977340829c02f97b8b13c8d/website/site/lumen/study/runs.csv
[six-replay]: https://github.com/moonframehq/moonframe/blob/2b4519e7f50467528977340829c02f97b8b13c8d/website/site/lumen/study/replay.zip
[six-chart]: https://github.com/moonframehq/moonframe/blob/2b4519e7f50467528977340829c02f97b8b13c8d/docs/lumen/benchmark.png
[seven-csv]: https://github.com/moonframehq/moonframe/blob/8397ebd503dc4d684b1e23751c2f6c6a03f842d5/website/site/lumen/study/runs.csv
[seven-replay]: https://github.com/moonframehq/moonframe/blob/8397ebd503dc4d684b1e23751c2f6c6a03f842d5/website/site/lumen/study/replay.zip
[seven-study]: https://github.com/moonframehq/moonframe/blob/8397ebd503dc4d684b1e23751c2f6c6a03f842d5/website/site/lumen/index.html

For each published comparison include source commits for the runner, engine
and binaries, build flags, tool versions and hashes, hardware, OS, task
definitions, raw rows, failures and a tested replay command. Report model
quality separately from harness overhead.

## N · Release sequence

| Milestone | Owners | Exit demonstration |
| --- | --- | --- |
| 0 · Contracts | A, B, M | Standalone build, two equivalent entry points, fake host, versioned trace and a baseline |
| 1 · Private alpha | B–G | First vertical slice, actual approved edit, denial, cancellation, print and JSON pipelines and session restore |
| 2 · Compatibility beta | E–L | Onboard a provider, import and approve MCP, load a skill, run concurrent children, compact, hand off and recover after reboot |
| 3 · Release candidate | A, L, M, N | Reproduce the comparison in a second clean VM, run real-model smoke tests with consent, validate platform packages and rollback |
| 4 · Stable | All owners | Publish tested platform and compatibility matrices, limitations, migration guide, signed artifacts and reproducible results |

- [ ] Package Linux, macOS and Windows builds with checksums, signatures,
  shell completions, manual pages, archives and package manager recipes.
  Test Homebrew and a reviewed install script. Validate upgrades and removal
  in clean environments. Ship `lm` as an alias or launcher that preserves
  arguments, signals and exit status. Never overwrite an unrelated `lm`.
- [ ] Test migration and downgrade with existing sessions, profiles and
  an older helper. Preserve user data on uninstall unless removal is explicit.
  Document sandbox, local inference and credential support per platform.
- [ ] Publish a quickstart, permission guide, configuration reference,
  troubleshooting steps and the parity matrix. A feature with a failing
  or absent platform test stays marked experimental or unavailable.

## Brief for a new implementation space

> Take workstream **[ID]** from `plans/lumen.md` at **[revision]**. Read the
> target repository's instructions and the relevant part of the built-in
> integration plan. Work within the assigned scope. Start with a failing
> fixture or measurable baseline. Coordinate shared interface changes with
> A. Use isolated profiles and scripted services. Report the exact checks,
> evidence, limitations and revision needed by the next consumer.
