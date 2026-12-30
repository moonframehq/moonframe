# Durable events and jobs for plugins

Status (2026-12-27): built, all three parts.

Plugins of different authors already share values through topics
(`topic:<name>`), but a topic keeps only its last value, has no owner, and
does not say who published. And a plugin can't have work done on time across
launches. This adds, without changing topics:

1. **Events**: a stream each plugin owns, kept on disk, which every subscriber
   reads at its own pace.
2. **Jobs**: scheduled runs of a plugin, by the existing scheduler service.
3. **Events that wake chats**: a stream as a source for a schedule.

## 1. Events: `provider:events`

A native provider, in a crate of its own (`crates/moonframe-events`, feature
`events`), with SQLite in the app's state folder on a thread of its own.

| A mod sends | Meaning |
|---|---|
| `{ publish = "reading", data = ..., key? = "..." }` | Adds an event to `<its mod>/reading`. A `key` seen before in the stream adds nothing, so a retry is safe. |
| `{ follow = "weather/reading", from? = "now" \| "start" }` | Follows a stream. `from` counts the first time only; later it goes on where it was. |
| `{ ack = "weather/reading", seq = 12 }` | Handled up to 12. The next comes. |
| `{ unfollow = "weather/reading" }` | Stops, and forgets the place. |

A request may carry `id`; it is answered `{ events = "<action>", id, ok, error? }`,
and `publish` also with `seq`, once the event is on disk. Without an `id` only a
failure is answered, as each answer runs the mod's `update` and draws it again.

A follower's `update` hears one event at a time:
`{ event = { stream, seq, by, at, data, attempt } }`, `by` the publishing mod
and `at` unix seconds. One not acknowledged comes again, later each time, and
at once at the next launch. So delivery is at least once and in order within a
stream. An event that keeps failing is set aside after a limit, is counted in
what the follower can see, and lets the next through.

Rules:

- **Only the owner publishes.** The first part of a stream's name is the
  sender's mod, which the host knows and the message cannot say.
- Like topics, any mod may follow any stream. The docs say so.
- Sizes, events per stream, age, streams per mod and publishing rate are
  capped. A follower that fell behind what is kept is told how many it missed,
  never silently skipped.
- `app.events` holds no payloads.
- A mod's components publish as the mod. A mounted copy (`weather#2`) does not, as
  any mod may mount one with its own props; a chat's window (`window-3#shown`) does.
- With several windows, one of them hears each event; another takes over when it
  closes or does not answer. A closed window or a plugin turned off uses up no
  attempts: the app tells the provider (`crates/moonframe/src/app/hub/closing.rs`).
- A plugin of another package under the same mod name gets neither the old one's
  events nor its places. The numbers go on.
- The starter's `app/providers/events` serves Simple too, so Simple has none of its
  own.

Rust side, for part 3, in the crate root:

```rust
pub struct Event { pub stream: String, pub seq: i64, pub by: String, pub at: i64, pub data: serde_json::Value }
pub enum News { Published(Event), Packages }
/// Tells of every event once it is on disk, and as plugins change. Never blocks a publisher.
pub fn watch() -> std::sync::mpsc::Receiver<News>;
/// The newest event of a stream, with its package; opens the store read-only.
pub fn latest(stream: &str) -> Result<Option<(Event, String)>, String>;
/// The streams there are, each with the package its newest event came from.
pub fn streams() -> Result<BTreeMap<String, String>, String>;
```

## 2. Jobs: `provider:jobs`

The scheduler service keeps the time and the runs. Installing a plugin whose
`moonframe.toml` asks for the permission `jobs` approves its jobs, so they need
no review of their own. A run only sends that plugin a message: it runs no
command and starts no agent.

| A mod sends | Meaning |
|---|---|
| `{ schedule = "sync", every = 3600, data? }` | Every hour (at least 60 seconds). Sent again unchanged from `init`, it changes nothing. |
| `{ schedule = "brief", daily = "09:00", days?, zone?, missed? = "once" \| "skip" }` | At a time of day. |
| `{ schedule = "later", at = <unix seconds> }` | Once. |
| `{ cancel = "sync" }` | Removes it. |
| `{ done = "<run>" }`, `{ failed = "<run>", error? }` | Ends a run. A failed one, or one not ended in time, is tried again, later each time, up to a limit. |

Its `update` hears `{ job = { name, run, due, attempt, late, data } }`. Answers
are `{ jobs = "<action>", id?, ok, error? }`. Runs due while the app was closed
come at the next launch, as one by default. A mod sees and changes only its own
jobs. The user sees every plugin's jobs in Schedules, and can pause or delete
them. Removing the plugin, or taking the permission back, stops them. The 10
wakes a day of a chat are not spent by plugin jobs.

As built:

- A run has 10 minutes. It is tried again after 1, 5, 15 and 60 minutes, so five
  times in all, and at the next launch when the app quit during it, which counts
  as one of the five.
- `late` is there only from a minute on. Every message is answered, with or
  without an `id`. A run goes to one window.
- The host checks each message, and passes it on as `{ by = { plugin, mod }, msg }`.
  `plugin` is the package (`packages/github.com/<owner>/<repo>`), as two plugins may
  have one name. A run comes back as `{ plugin, msg }`, and the host tells it only
  to a mod that is still that plugin's.
  It tells the provider which plugins may, `{ plugins }`, as that changes, and
  nothing while there are none.
- A package the app itself requires has jobs only if it declares `jobs` and the
  user allowed it, like any other.
- The service sets no timer for jobs: it works out what is due when the app asks,
  and says when to ask next. The first job starts it, with schedules for chats on
  or off.
- At most 200 jobs may still run, of all plugins together, so the user sees each,
  and 50 of one plugin.
- A provider the app starts anew goes on with what the last one was told.
- Two copies of the app on one profile share the jobs and the events. A run notes
  its process, so a copy that opens leaves the others' runs alone. A small crate,
  `moonframe-bell`, has them tell each other of changes through a watched folder.
- A job the user paused stays paused. One they deleted is refused, whatever the
  plugin changes, until they allow it again in Schedules.

## 3. Events that wake chats

A schedule may watch `source.latest` with the source `event:<stream>`. An agent
finds the streams there are through `schedule_actions`, proposes the schedule,
and the user approves it as today; the review names the stream and the plugin
that owns it. An event's data reaches the agent as untrusted data. All limits
of wakes stay. Several events between two checks count as one change, and the
chat is told so. A stream that is gone fails its checks and says why.

As built:

- `schedule_actions` lists the streams as `streams`, `{ source, plugin }` each.
  Only a listed one can be proposed. The service gets every name, and the newest
  event only of streams an active schedule or open review watches.
- The chat wakes at the next check, at least 60 seconds apart, not as the event
  comes. The host needs to run for a new event to reach the service; as it starts
  it hands over what came meanwhile.
- The result is `{ event = { stream, plugin, seq, at, data }, new_events }`. The
  service counts `new_events` from versions, which go up by the events published.
  `data` over 24 KiB is left out, with `left_out` saying so.
- Removing a plugin, or turning it off, keeps its streams for when it is back,
  but withdraws them: a schedule on one fails its checks and says why.
- A schedule is approved for the package the stream comes from, which the review
  names. When another plugin takes the mod's name, its checks fail and say why,
  until the user approves an edit.
- A service an older version of the app left running is replaced once a plugin
  has a stream. Chats that run then lose their schedule tools until they are
  opened again.

## Who has which files

One owner each. In another's file, claim it, make the smallest edit, release.

| Part | Owns |
|---|---|
| 1 | `crates/moonframe-events/`, `app/providers/events/`, `examples/plugins/{cups,day-log}/` |
| 2 | `crates/moonframe-chat/src/jobs*`, `{app,apps/simple}/providers/jobs/`, `crates/moonframe-packages/src/packages/permissions.rs`, a new migration and new modules in `crates/moonframe-scheduler/` |
| 3 | `crates/moonframe-chat/src/scheduler/events.rs`, `examples/plugins/schedules/`, the scheduler text in `apps/simple/components/simple-chat.luau` |
| Shared: lock, edit, release | `Cargo.toml`, `Cargo.lock`, `crates/moonframe*/Cargo.toml`, `crates/moonframe/src/natives.rs`, `apps/simple/moonframe.toml`, `types/`, `docs/`, the skills, `crates/moonframe-chat/src/{lib,scheduler}.rs`, existing files of `crates/moonframe-scheduler/` |
