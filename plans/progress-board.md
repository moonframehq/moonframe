# Progress boards in Simple

Implemented in this checkout on 2026-12-26, after #698, #729 and #740.
The reference is E in `design/progress-board/mockups.luau`. The implementation
is in `crates/moonframe-boards/src/progress.rs`, `progress/model.rs` and
`apps/simple/components/progress-board.luau`.

## Caller and trust

The window pass establishes the chat. On the socket worker, #729 matches
`_meta["claudecode/toolUseId"]` to an in-flight tool in the latest 128
transcript entries. It retries after 10 and 40 ms. A parent identifies the
helper. A recognized call without a parent identifies the main agent.
Unknown, late, ended, malformed and omitted calls cannot verify a step.
A client without ids keeps its legacy diagram author. An unrecognized id
gets a fresh diagram author with no undo. The transcript can omit steps,
including after the ACP helper step cap. There is no retrospective relabeling.

This protects cooperating agents against accidental interference. The agent
process supplies both the call id and the transcript. It can misrepresent
either. Never use this distinction to authorize access to accounts or files.

## Tools and storage

```json
{"title":"Release","jobs":[{"id":"search","title":"Search","steps":[{"id":"index","text":"Index titles"}]}]}
```

`progress_open` takes that object and returns a `progress:…` id. Simple's
brief asks the main agent to open a board before parallel work and give each
helper its job and reporting instructions. A recognized helper cannot open
one. Only a recognized main agent can replace unfinished work. No one can
replace a board with an unanswered question.

```json
{"board":"progress:…","job":"search","step":"index","state":"now","line":"Reading titles"}
{"board":"progress:…","job":"search","step":"index","state":"said","add_steps":[{"id":"test","text":"Try a query"}]}
{"board":"progress:…","job":"search","step":"index","state":"checked"}
{"board":"progress:…","job":"search","question":"Include archived pages?","choices":["Include","Skip"]}
```

Each line is one `progress_report`. The first identified helper to report
owns the job by parent id. Unidentified callers can report only on unowned
jobs, by id alone. They cannot take over a claimed job, even if its owner
has stopped. Only `Caller::Chat` may check a reported step, separately,
without refreshing the helper's timestamp. No report can regress a completed
step. Job ids are unique within a board, step ids within a job. The limits
are 12 jobs and 24 steps per job.

The provider keeps one current board per chat in a private SQLite file
beside its profile's boards key. Each report reads and writes in an immediate
transaction. Opening another replaces it. Closing a chat or allocating a
new numbered window deletes the old board and advances the window pass
generation in the same transaction. The launch worker resets access before
issuing the pass, even for a chat started ahead. Taking that chat on the
first prompt and resuming an existing chat both keep the pass valid.
Each write checks the generation captured before caller lookup, so a
delayed request cannot recreate a board after revoke.
`board_read` reads a full snapshot in that chat, without parent ids.
The distinct id space keeps diagram editing, grants, copying and undo away
from progress. There is no cross-chat sharing, revision history or custom
agent styling of trusted controls.

## Display and replies

The compact board replaces #740's pill when present. A job opens its steps
in Progress, with a link to the corresponding sub-agent when available.
The panel button opens the whole list. Questions come first. A linked helper
that ended with unfinished work shows Stopped. After 30 minutes without a
report, an unfinished job shows its age. The shell requests the visible
chat's board, then mounted components subscribe directly. A minute wake
runs only for visible unfinished work. Hidden chats still surface questions.

A question accepts two to four labels. The stdio reader dispatches waiting
reports on bounded workers and serializes only the output. Replies may
arrive out of order. The socket thread releases the store lock before
waiting. A shell choice must match a live question id and one of its labels.
The shell labels helper questions separately on the panel and Home and
gives them their own navigation alongside other chats’ permission requests.
Both the card and the reply tell the recipient that no permission is granted.
Questions are transient and expire after 120 seconds. Cancellation, EOF,
revoke and shutdown withdraw them.
If a client gives up sooner or the helper cannot continue, the brief asks
it to stop, return the question and let the main agent resume the work.
There is no automatic agent restart or ownership transfer.

## Evidence and limits

- `moonframe-boards` provider tests exercise the real socket, four concurrent
  writers, diagram conflict and undo, ownership, timestamps, persistence,
  window reuse, pass issuance and resumption, shared stdio, cancellation, timeout, and shell-only answers.
- `moonframe-core` tests in `tests/simple_asks.rs` open Simple with local
  data, check quiet work and question routing, and include an ignored
  four-helper dispatch benchmark.
- The headless captures use the actual Simple shell and components with
  seeded jobs and a local chat preview. The release frame comparison uses
  the same capture binary and machine, alternating the helper updated every
  250 ms. Each helper updates once a second. The baseline loads the original
  Luau from `5b4e349b4`. The comparison changes visible job labels and lines.
  With `RUST_LOG=moonframe::perf=debug`, skipping five warmup samples and
  taking the next 30, median frame build was 0.25 ms before and 0.31 ms
  after, p95 0.96 and 0.89 ms. Median provider publication including Luau
  views was 1.3 and 1.7 ms. These measure CPU work with forced capture draws,
  excluding GPU presentation, model latency and SQLite. The separate
  dispatch test measures the direct subscription optimization. In a debug
  build, 24 reports in groups of four had a median of 8.29 ms via the shell
  and 5.52 ms sent directly to the component (p95 14.00 and 6.62 ms).
- No live model call or external prompt was sent. Real Claude and Codex
  metadata, end-to-end client patience, automatic delegation and resumption
  remain unverified. Codex is installed locally. Clients without a matching
  call id use unlinked reporting and cannot check work.
