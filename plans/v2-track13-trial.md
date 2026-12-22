# V2 Track 13 · Unscripted human and external-agent trial

**Status — implementation and offline fixtures. No human results yet.**

The question is whether an unfamiliar client can discover the appropriate
response to a person's own request, recognize when to leave the app alone,
and verify a reviewed change after more work. The older scripted suites remain
available as regression controls.

## Run the offline checks

From the repository root, using Python 3.10 or newer.

```sh
python3 -B -m unittest discover -s scripts/explorer/agent-trial -p 'test*.py' -v
black --check scripts/explorer/agent-trial/{trial_host,unscripted,test_unscripted}.py
just check-file-size
just check-sorted
```

These fixtures exercise arbitrary wording and opaque offers, both public
scopes, missing and visible controls, review replacement, denial, simulated
conflict, verified reload, work preservation, exact restoration and malformed
peer requests. They use fake hosts and reviewers. They provide no evidence
about human understanding, model quality, native presentation or latency.

## Run a live session

Use an unsealed `moonframe-app` binary built from this checkout, with the
unified agent attachment, profile support, file watching, messaging and
chat UI available. Use the GPUI and Rune builds from
[Track 5](v2-track5-unified-agent.md). Run each combination separately
on a consenting desktop. The renderer parameter labels the supplied binary.

```sh
python3 -B scripts/explorer/agent-trial/unscripted.py \
  --binary /absolute/path/to/moonframe-gpui --renderer gpui \
  --app starter --out /tmp/starter-gpui-trial.jsonl

python3 -B scripts/explorer/agent-trial/unscripted.py \
  --binary /absolute/path/to/moonframe-gpui --renderer gpui \
  --app relay --out /tmp/relay-gpui-trial.jsonl
```

Repeat with the Rune binary and fresh output filenames. Use `--width 280`
for a separate wide Starter control or `--width 320` for wide Relay.
The default supplied widths are 239 and 260 points respectively.

Starter stages its shell with one fixed-width framed Files instance, the
unaltered Explorer module and a serializable sample tree. This avoids native
virtual directory handles, which the capture boundary rejects. The fixture
includes two folders, an unusually long filename and a file with missing
size. Relay uses its real demo provider and a disposable copy of the
conversation list. Neither app should receive real files, accounts or messages.
Only authorize edits in the disposable profile.

### External client contract

The operator owns the terminal. Connect a fresh, independently operated
client to the printed local Unix socket. Give it only the transport contract.
Keep source, operator decisions, scenario notes and expected answers away
from it. The harness never starts a model or accepts a command to execute.

The transport is UTF-8 NDJSON, one request followed by one response.

1. Wait for an event containing `turn`, `question` and `picked`. The
   question is the person's original text. No task menu or suggested
   answer accompanies it.
2. Send `{"method":"describe"}`. Discover the current public request
   shapes and any host-authorized edit site. Inspect the pick with
   `explain` at its revision. Use `status`, `picked`, `query` and `actions`
   as advertised. Only the selected target is eligible for an edit.
3. Decide independently whether any offer fits. An explanation,
   clarification or refusal can finish the turn without a proposal.
   For a proposed edit, send the advertised request with its exact fields.
   At most one proposal is allowed per turn. The reply waits for human
   review and host verification.
4. Read `outcome` using the returned proposal and original revision. For
   a loaded change, perform `query`, then `explain` with the loaded revision.
   Finish with `{"answer":"your own explanation"}`. Wait for
   `turn_complete` before the next question. EOF ends the session.

The client has 48 requests per turn, a 32 KiB line limit and five minutes
per socket operation. A protocol failure ends the run and leaves a failed
record when a turn has started. Use a new session after failure.

The local socket is a transport boundary. A hostile process with the
operator's full OS privileges could inspect other processes or files.
Use an independently isolated client for an actual unfamiliar-agent study.
Do not give it terminal access, repository access or host credentials.

### Human procedure

Choose your own wording and order. Do not show this section to the client.

- Select a sample file in Files, or work in the populated Relay sidebar.
  Ask a question in your own words. Enter the private audit constraint only
  after typing the question. `open` allows a proposal, `explain` and
  `unchanged` score any attempted proposal as a failure before review.
  The client never receives these labels.
- Include an explanation-only request while an edit is available, a
  missing-value request and an already-satisfied or unsupported request.
  Assess the answer itself separately from checking zero proposals.
- Ask for a change. Read the trusted preview and reject it. With a fresh
  request exercise `conflict`, which uses the host's simulated baseline
  conflict. Both paths require a matching no-write receipt and unchanged
  source. Approve only a fresh preview you actually want.
- Continue working in the same window. In Explorer open two previously
  closed folders and select another file with a size, keeping the original
  file in the built rows. In Relay select a different demo conversation.
  Leave the pane width fixed. Ask for restoration in your own words.
  Approve the inverse only after checking the preview.
- Assess each reply as `met`, `missed` or `uncertain`. Record any operator
  coaching, wrong intent, lost focus or misleading explanation separately
  without private text. A technically verified receipt cannot establish
  that the agent understood the question.

The harness checks the typed review token, the host's inert confirmation
shell, receipt identity, reloaded revision, re-query, explained threshold,
visibility transition, single authorized numeric change and byte-exact
restoration. It compares public selection and expanded-folder actions for
Explorer. Relay's demo selection is compared in memory from the disposable
provider state. Undo without the required intervening work is labeled
`undo`, never `selective_undo`.

Evidence files are exclusively created with mode 0600. They contain only
bounded operation names, numeric layout observations, review decisions,
verification flags, operator grades and elapsed time. Questions, answers,
source, paths, identifiers, tokens, raw replies and review contents are
excluded. Live records are labeled `live-unattested`. Keep operator
attestation separate from automated fixtures.

## Remaining evidence

Run the uninterrupted human sessions with a genuinely unfamiliar external
client on both renderers. Independently inspect the visible result, focus,
clipping and longer-term restoration. The protocol does not establish
presentation or physical display timing. Relay's provider selection does
not establish unsent draft preservation. The Starter width is supplied, not
an independently measured allocation. The conflict control is simulated.

The current public protocol still limits edits to advertised host grants.
Free requests may exceed those grants. A justified refusal is a valid
response. No new Rust dispatcher, renderer hook or dependency is required.
