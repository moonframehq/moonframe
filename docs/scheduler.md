# Running Moonframe Scheduler

`moonframe-schedulerd` is a Unix service with a private socket, SQLite
database and MCP stdio bridge. Multiple apps can share a process. It runs
without GPUI, Luau, an ACP agent or a window. Closing a bridge leaves the
service running. The same implementation runs as a standalone binary
or through a Moonframe executable built with the Unix `chat` feature.
An optional macOS LaunchAgent can supervise the standalone binary.

## In Simple

Open **View → Schedules**, choose **Enable schedules** and start a new
chat. Existing agent processes keep their startup tool set. A chat needs
a version of sheprd-acp with `--mcp-server` and guarded prompts.

> Every day at 9 AM Pacific, check my followed feeds. Only wake this chat
> when the headlines change. Summarize new releases.

The agent proposes a calendar trigger with `source.latest` version 1,
input `{"source":"simple-feeds"}`, and `wake_conversation` with
`target: "current"` and `when: "changed"`. Simple publishes the first
ten entry IDs and titles from its feed reader on completed refreshes.
Reordering, a title change or removal can count as a change. Read and
star flags are omitted. The protected local database keeps the most recent
snapshot. The source is available once the feeds provider has published.

### Events of plugins

> When the weather plugin reports a new reading, look at it and tell me if I
> should leave earlier.

A stream of [events](plugins.md#events) a plugin publishes is a
source too, `event:<plugin>/<stream>`. `schedule_actions` lists those there are
in `streams`; one that is not listed can't be proposed. The review names the
stream and the plugin that owns it.

- The chat wakes at the schedule's next check, not the moment an event comes.
- Several events between two checks are one change. The result holds the newest
  as `event`, and `new_events` says how many came; the chat is told both.
- What came while Simple was closed is found as it starts. Events from before
  the approval don't count, unless the plan says `include_existing`.
- A check never waits for Simple: it reads the newest event the service was
  handed. One handed over after a check that was late counts at the next.
- An event's `data` is the plugin's word. The agent gets it as one line of JSON,
  marked as untrusted. Over 24 KiB of it is left out, and `left_out` says so.
- When a stream is gone, the checks fail and the runs say why. If it begins
  again, its next event counts. Removing a plugin or turning it off
  withdraws its streams until it is back.
- The approval is for the package the stream comes from, which the review names.
  When another plugin has taken the name, the checks fail and say so, until you
  approve an edit of the schedule.
- The service gets the names of the streams, 64 of one plugin and 1,000 in all,
  with those watched always among them, and the newest event only of those an
  active schedule or open review watches.

### Checks and reviews

For a fixed check every morning regardless of changes, use a reminder
with a wake on success.

**New** makes one without an agent's help: a reminder for you, or a question
for one of your open chats, on the days you pick, every few minutes, hours or
days, once, or only by hand. **Edit** on a schedule opens the same form, also
for one an agent proposed; what the form does not show, such as the source it
checks and its limits, stays as it was. Saving applies at once and turns on a
schedule that was paused or over. A chat is asked for at most 30 days, counted
from the save.

Reviews expire in ten minutes. Only the guarded Schedules activity can
enable or approve in Simple. **Agenda** lists schedules by when they run next, and **Week** lays out the
seven days from today, both in your own time zone. A job expands to show its
plan, its last twenty runs and their outcomes. **Run now**, **Pause**,
**Resume**, **Delete** and saving the form there apply at once, as the click is your decision;
**Delete** asks first. The same asked by an agent waits for your review.
**Run now** checks the same approved conversation settings as the recurring
job. If the model or permission mode has changed, restore it or review an
updated schedule before running. **Resume**, or saving an edit for the same
chat, after such a change waits for your review.
The inbox combines local notifications
and passive chat results labeled with their destination. A new result
while open requests a generic desktop notification without its contents.
The badge exposes only status and counts. The activity has no agent controls.

Simple starts a detached service on demand and on returning to an enabled
profile. No login item is installed. The service can run schedules after
quit, using the last published snapshot. **Feed refresh and conversation
delivery need Simple running.** Unclaimed results wait up to 24 hours.
The receiver listens for invalidations and scans pending deliveries on
startup and reconnect. A review binds the chat ID, agent, mode, model,
work directory and session. After a restart, only a session that was
running when the app closed can resume automatically. Simple rechecks
its identity before sending an idle-only ACP BoundPrompt. User drafts,
queued prompts, active turns, pending permissions and Auto take priority.
Chats in modes that skip permission prompts cannot be approved for wakes.
Simple suppresses its automatic window-edit allowance during scheduled turns.

One authorized wake can submit one prompt. The host correlates the ACK,
tagged user entry and matching turn summary. The wall limit bounds how
long Simple waits for evidence. ACP has no turn-scoped cancel here, so
an agent may run longer. A timeout or lost connection yields an unknown
outcome and holds further deliveries. After a disconnect, automatic
approvals stay off across reconnects until you review the hold. On restart,
Simple pauses automatic answers before reattaching agents. The operator
command `scheduler_admin guards` returns the receiver handles with a saved
hold or an authorized or started delivery. Once this check succeeds,
unaffected conversations regain their normal settings.
Check the conversation, then use
**Go on…**, then **I looked at it, go on**, to release future work. An ambiguous turn is never resent.

The native provider setting is `scheduler = "schedules"`. The directory
beside the profile chat store (normally
`$XDG_STATE_HOME/moonframe/chat/simple.schedules`) holds the private socket,
SQLite database, credentials and session pins. An app of your own that has
chats sets `store` in the `chat` provider's settings: without it, it shares its
chats, their schedules and the events they watch with any other app on that
profile name. Treat the directory as
sensitive. Simple uses the scope `simple`. Agent grants share schedule
visibility within this profile and restrict targeted proposals to the
issuing chat. Like all local file credentials, these require a trusted OS
user. Never grant untrusted agents arbitrary access to the state folder.
The embedded process entry point is `moonframe mcp scheduler` followed
by the standalone arguments. Set `MOONFRAME_SCHEDULER_BIN` to use a
standalone executable. The agent bridge receives only `mcp DIR --chat ID`
and reads its scoped credential in that directory. Other apps can use
the standalone protocol with their own receiver and scope.

Run `cargo test --locked -p moonframe-chat --test peer` for the Unix
end-to-end check. It uses a real daemon, stdio bridge, native provider
and a synthetic ACP peer in a disposable profile.

### Jobs of plugins

The same service keeps the jobs of [plugins](plugins.md#work-at-set-times), in
tables of their own (`plugin_jobs`, `plugin_runs`). They are not schedules: they
hold no action, wake no chat and need no review, since the user allowed the
plugin `jobs`. The two never cross:

- The app checks the permission at every message to `provider:jobs`, and tells
  the provider which plugin asks, by its package. A message can't say so itself.
- A run is told only to a mod that is still that package's, so another plugin of
  the same name, or a mod in the user's folder, does not get it.
- Schedules, a plugin Simple ships and has on, shows every job that may still run: at most 200 for all plugins
  together and 50 for one, with those over in the room that is left. When all 200
  are taken, those of a plugin that is off or gone make room for a new one.
- A job the user deleted stays refused until they allow it again there. It is
  listed apart (`jobs_deleted`), so it takes no room from those that may run.
- Only the operator may use the `jobs_*` operations. No agent's MCP tool lists,
  makes or changes a plugin's job, and no plugin can reach a chat's schedule.
- A chat's limit of wakes a day counts none of a plugin's runs.

A plugin's first job starts the service, even with schedules for chats off, and
makes the file `jobs` in its directory. The service works out what is due when
the app asks, and each reply says when to ask next. It does nothing for these
jobs while the app is closed. `jobs_roster` tells it which plugins may have jobs.
The jobs of any other stop, and are deleted after 30 days, except those the user
paused or deleted: a plugin that comes back later does not undo that.

The service is always in the app's own state folder. No provider setting moves
it, and two apps never share one. An app that runs without a profile keeps its
jobs in `chat.schedules` there, beside the `chat` folder of the profiles.

Two copies of an app may run on one profile. Each run says which process has it,
so a copy that opens takes up only the runs of one that is gone. Each tells the
others as it changes the jobs (a file in `<profile>.jobs-bell`, beside the
service), so whichever is left does what comes due. None looks on a timer.

An app that was updated replaces a service of an older version that doesn't
know these operations. What it kept is on disk.

## On another computer

Simple can put the scheduler on the user's other computers, those saved in
Sheprd and those `~/.ssh/config` names. This is off
(`scheduler_elsewhere = false` in `apps/simple/providers/chat/provider.toml`)
until schedules can be made there: for now it runs with nothing to do.

With it on, the Schedules page lists the computers. None is reached before its
button is pressed. The app then looks what the computer is, says what it would
install, and on **Install** downloads `moonframe-schedulerd` of its own version
from the release, checks it against `SHA256SUMS`, and copies it over the SSH
login. The computer needs no internet, no administrator and no open port.

- All of it is in `~/.local/share/moonframe/schedulers/<key>/` there: the
  program, and its database and socket in `state`. The key is this app's own,
  so two computers of the user's never share one.
- Linux runs it as the systemd user service `moonframe-scheduler-<key>`, with
  lingering turned on so it outlives the login and starts with the computer.
  Where that is refused, the page says so. macOS runs it as the launch agent
  `dev.moonframe.scheduler.<key>`, from when the user logs in.
- The operator credential is kept on this computer, in
  `simple.schedulers.json` beside the chats' records, and is not written there.
  An agent that can run commands there as the user can still change the
  database: install it only on a trusted computer.
- **Update** replaces the program and keeps the schedules. Removing it deletes
  the folder, schedules and all, and leaves lingering as it is.

To try a build of your own, set `MOONFRAME_SCHEDULER_BUILDS` to a folder with
files named as the release names them.

## Try it without touching any personal schedules

From the workspace root, run `cargo test --locked -p moonframe-scheduler`.
The process test needs Python 3 and its standard library. It starts a real
daemon and clients in a disposable directory, kills and restarts the
service, completes a simulated conversation turn and waits for a real
timer. No external agent or account is involved.

To run the service yourself, build it with
`cargo build --locked -p moonframe-scheduler`. For a private development
session use a fresh, short path on a local filesystem:

```sh
bin="$PWD/target/debug/moonframe-schedulerd"
base="$(mktemp -d /tmp/moon-schedule.XXXXXX)"
state="$base/state"
operator="$("$bin" init "$state")"
"$bin" serve "$state" &
scheduler_pid=$!
```

Wait for the socket `$state/s` before connecting. Init creates the state
directory with mode 0700 and writes the operator token once to stdout.
Keep the token in protected storage for a persistent installation. Use
the same state directory after restart. A file lock prevents a second
writer. For a supervised process the program arguments are the absolute
binary path, `serve` and the absolute state directory. No operator secret
is needed to launch it. To stop this example use `kill "$scheduler_pid"`.
Restart with `serve` again. Never initialize over existing state.

### Optional macOS supervision

Install a stable copy of the executable and initialize a persistent state
directory first. Stop any foreground copy. Running
`moonframe-schedulerd launchd DIR` prints a LaunchAgent plist using the
current executable and absolute state directory. It contains no credential.
For long state paths the service and its clients create a short-lived
private directory alias under `/tmp` to bind or connect. The socket stays
at `$state/s`. Native Rust clients can use `moonframe_scheduler::connect`
to handle both short and long paths.
Review the printed paths before installing. Avoid a temporary worktree or
build path for the installed program. For a new installation where
`$bin` and `$state` point at those permanent locations:

```sh
plist="$HOME/Library/LaunchAgents/org.moonframe.scheduler.plist"
mkdir -p "$HOME/Library/LaunchAgents"
(set -C; "$bin" launchd "$state" > "$plist") &&
  plutil -lint "$plist" &&
  launchctl bootstrap "gui/$(id -u)" "$plist"
```

To stop supervision use
`launchctl bootout "gui/$(id -u)/org.moonframe.scheduler"`. Move the plist
out of LaunchAgents to disable future login starts. The database remains.

### Pair clients

The admin command reads a credential from the environment and accepts a
JSON object or `-` for stdin. The latter avoids putting payloads in argv.
Use a trusted launcher. Do not export the operator's credential globally,
give it to a model, or put it in project settings. For example, from the
same shell as above, using jq:

```sh
scheduler_admin() {
  MOONFRAME_SCHEDULER_TOKEN="$operator" "$bin" admin "$state" demo "$@"
}
agent_grant="$(scheduler_admin grant '{"role":"agent"}')"
agent_token="$(printf '%s' "$agent_grant" | jq -r .data.token)"
```

Configure the MCP host to spawn `moonframe-schedulerd mcp DIR`, injecting
only that agent token as `MOONFRAME_SCHEDULER_TOKEN` in the bridge's
environment. Keep `data.grant_id` to revoke the grant later. Use a separate
`{"role":"receiver"}` grant for the host process implementing delivery.
Neither role can approve a review. A direct local client can also connect
to the socket, write `mcp SPACE token LF` once and then use the same MCP
frames. Do not include the authentication line in stdio. The server closes
unauthenticated connections. There is no network endpoint.

The scope (here `demo`) is the isolation boundary. Every agent grant in
one scope can read its schedules and reviews. Use separate scopes for
distinct profiles, trust levels or private conversations. A scope has one
logical receiver installation, with multiple clients possible. After the
host binds a conversation, issue an agent grant with
`{"role":"agent","current":"BINDING_ID"}` to resolve current to that
binding and constrain its target choices. This does not hide other jobs
in the same scope. Unbound agents can propose explicit targets from
discovery. The person reviews all job changes.

The local trust model assumes the operator protects the state directory
and grants against other processes, including any agent with shell access.
Local files contain plaintext plans and results. Do not expose the service
to untrusted same-user code with filesystem or process inspection access.
Revoking a grant with `scheduler_admin revoke '{"id":"GRANT_ID"}'` cuts off
that client. Previously approved schedules belong to the scope. Pause
or delete them separately, or revoke the target binding to stop new wakes.

## Schedule an action

Use MCP 2025-11-25 initialization, `notifications/initialized`, then
`tools/list`. Call `schedule_actions` to discover actions, targets and the
event stream. Each mutation uses a new opaque request_id. On a transport
retry reuse the same ID and arguments. Read the review ID from
`result.structuredContent.data.review_id`. Here is a tools/call example:

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
  "name":"schedule_propose","arguments":{
    "request_id":"demo_daily_1",
    "plan":{
      "title":"Read the daily brief",
      "trigger":{"kind":"calendar","days":"daily","time":"09:00","zone":"America/Los_Angeles"},
      "action":{"id":"reminder","version":1,"input":{"message":"Read the daily brief"}},
      "delivery":{"kind":"notify","when":"success"}
    }
  }
}}
```

The person inspects `scheduler_admin reviews` and
`scheduler_admin review '{"id":"REVIEW_ID"}'`, then chooses
`scheduler_admin approve '{"id":"REVIEW_ID"}'` or the corresponding
`decline` command. Reviews expire after ten minutes. The agent reads
`schedule_review` to confirm the outcome. Edit by replacing the full plan
and passing `replace` with job_id and if_revision. Pause, resume, delete
and run-now use the same review boundary. Manual occurrences preserve
cadence. An at trigger uses a UTC time, every accepts 60 to 2592000
seconds, calendar accepts daily or weekdays like ["mon","wed"], and
manual has no automatic run.

The default after downtime is one catch-up check. With missed=skip,
occurrences at least a minute late are skipped. Repeated local times run
once. A missing local minute advances to the first valid minute. The
service waits on the nearest deadline or IPC. It recalculates wall time
at startup, on requests and on timer wake. It does not wake sleeping
hardware. Where monotonic timers pause during suspend, a request or
restart may be needed to notice an overdue check immediately.

### Built-in actions and delivery

- `reminder` returns its message on success. Local `notify` writes to the
  durable operator inbox, readable with `scheduler_admin inbox`. No OS
  banner or remote push is sent. Inbox and reviews show up to 20 entries
  per page and accept an optional numeric offset.
- `source.latest` compares a host-published monotonic version to the last
  successful check. Publish an initial snapshot before creating the job.
  For example, run
  `scheduler_admin publish '{"id":"ci","version":1,"result":{"state":"running"}}'`.
  Use `{"id":"source.latest","version":1,"input":{"source":"ci"}}`
  in the plan. After approval the host can publish version 2 with a new
  result. Multiple updates between checks collapse to the latest snapshot.
  Set baseline=include_existing to count the first snapshot. Withdrawing
  a source makes checks fail without advancing their saved version.
  A host without a source version can use the operator operation
  `snapshot` with `id` and `result`. A changed object advances the stored
  version atomically. Equal objects keep the version across restarts.
  Source versions continue increasing after withdrawal.
  Streams of events have two operations of their own. `streams` with
  `{"streams":["weather/reading"]}` names all there are, withdraws the sources
  of those gone, and answers `{"watched":[…]}`. `stream` with `stream`, `seq`,
  `at` (unix seconds) and `result` hands over the newest event of one, as the
  source `event:weather/reading`. Its version counts events. An older or known
  `seq` changes nothing. The daemon does
  not query GitHub, feeds or arbitrary URLs. The publisher supplies data.
- `chat` and `publish` need a receiver. A wake additionally needs an
  authorized host capable of enforcing the turn budget. The host must
  store a stable local handle and generation, recheck the exact chat and
  enforce the deadline, tool restrictions and stop state. Agent content
  is labeled as untrusted result data after the approved instruction.
  Simple implements the receiver in the native chat provider. Sheprd
  integration and Wasm actions are separate work. This change adds no WIT
  interfaces or general command execution.

## Receiver integration

Follow the [MCP and callback specification](../plans/scheduler-protocol.md)
for the frames. The CI action in that design is illustrative. Substitute
`source.latest` and a published source for a working watch. The receiver
uses a second MCP connection independent of the agent. Register, bind,
subscribe to the events resource, drain schedule_events and scan
receiver_pending on every reconnect. An updated resource is a hint. Hosts
without an active listener must reconnect to collect pending deliveries.
The daemon does not start the host.

Persist the delivery ID locally before accept. Wait behind user work.
Authorize once immediately before using the result. Deduplicate submissions
by delivery ID across restarts. If authorization is ambiguous, check
receiver_status and retry the identical request only while valid.
A chat wake requires started and completed receipts for the same turn.
For a passive update, upsert by delivery ID and report a publication ID.
If an authorized turn goes missing, inspect the host ledger. An unknown
outcome leaves a durable hold visible through `scheduler_admin holds`.
After reconciliation the operator can use
`scheduler_admin release_hold '{"id":"DELIVERY_ID","binding_id":"BINDING_ID"}'`.
This permits future deliveries and never resubmits the ambiguous one.

Resource URIs are limited to 512 UTF-8 bytes, with up to 128 subscriptions
per connection. Other limits include 1 MiB per frame, 64 KiB per tool
argument object, 32 KiB per plan or source result, 100 concurrent pending reviews per scope,
512 live jobs per scope, 100 bindings, 24 hours for pending delivery,
a 30-second lease and a 15-second dispatch window. Wakes reserve one
turn, at most ten per binding per UTC day with a minute between starts.
A schedule keeps one wake waiting for its chat: a newer run replaces it, and
the older one shows as canceled. Wakes on a change each wait their turn.
Metadata history lasts roughly 30 days. Successful mutation keys last
31 days. Each scope can retain 2,048 agent mutations and 200,000 receiver
mutations independently. At capacity, new mutations return `rate_limited`
until keys expire. Retries still replay. Reads use no mutation keys. List
snapshots (64 per role per scope) and run cursors (4,096 per scope)
expire after five minutes. Run history pages use
a descending sequence cursor with live delivery status. Keep cursors per
grant. On cursor_gap rebuild state and resume at snapshot_cursor.

## Maintaining the contract

The daemon embeds the numbered SQL files in
`crates/moonframe-scheduler/migrations/`. For a schema change, add the
next numbered file and append its `include_str!` entry to `MIGRATIONS` in
`src/store/migrations.rs`. Keep released files and their order unchanged.
The runner applies all pending steps in a single immediate transaction
and sets SQLite’s `user_version` after each step. Leave transaction control
and version updates to the runner. Test the upgrade with a populated
database from the preceding version. Older daemons reject newer schemas.

Edit [the MCP catalog](../crates/moonframe-scheduler/catalog.json) directly.
The daemon embeds it and uses the same schemas for tool discovery and
validation. Rust tests check the wire examples in both scheduler plans
against those schemas.

```sh
cargo test --locked -p moonframe-scheduler
cargo clippy --locked -p moonframe-scheduler --all-targets --no-deps -- -D warnings
```
