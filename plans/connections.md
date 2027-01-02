# Connections: accounts and their data, as plugins

Status (2026-12-23): steps 1 and 2 are built: this Mac's calendars in Simple
(`crates/moonframe-calendars`), and Settings with the Connect card over a
crate any app can use (`crates/moonframe-connections`; see "Connections" in
`docs/library.md`). Decided: calendars come first, and a connection belongs
to one app. The rest is proposed.

A person connects Simple to a service (their calendars first), and the
agent and the windows it builds can use what is there. Each service is a
plugin that keeps its own data. Nothing here is Simple's alone: any
Moonframe app gets it.

Models: a Sheprd review service (one protocol, Greptile is one server of
it) and MS-HUB's connectors (Work IQ among them: a connector fetches, the
app stores, shows and audits).

## 1. What exists, and what is missing

| Need | Today | Missing |
| --- | --- | --- |
| Install a service | Packages, the Plugins window, consent per capability | A way to say "this is a connection" |
| Run it | Sandboxed `wasm` provider, `start = "always"` | |
| Reach its API | `http`, limited to declared hosts | CalDAV's `PROPFIND` and `REPORT`: only the seven usual methods are allowed |
| Keep secrets | `secrets`, in the system keyring, per provider and folder | |
| Sign in | The `sign-in` component (in progress on `worktree/cool-wood-f652`) | The browser OAuth flow itself. Moonmail has one, in its own crate |
| Keep data | `storage`: keys and JSON, 1 MiB a value, 64 MiB in all | Queries (by date, by text), and room for mail |
| Share data | Publish it as `app.<provider>` | Privacy: every mod sees all of `app`, agent-written windows too |
| Let the agent use it | MCP servers the app offers, such as `user_location` | A tool over connected data |

So most of the plumbing is there. The new work is the last four rows.

## 2. The shape

```
service ──http──▶ connection plugin ──records──▶ host store ──query──▶ windows
                  (wasm, sandboxed)              (SQLite, one           agent (MCP tool)
                        ▲                         per connection)
                  host sign-in (browser, keyring)
```

A connection fetches and hands over records. The host signs in, stores,
answers queries and decides who may ask.

### 2.1 A connection is a provider that says so

```toml
kind         = "wasm"
start        = "always"
capabilities = ["http", "auth", "records"]

[connection]
title = "Google Calendar"
gives = ["calendar"]

[http]
hosts = ["www.googleapis.com"]

[auth]
kind      = "oauth"
authorize = "https://accounts.google.com/o/oauth2/v2/auth"
token     = "https://oauth2.googleapis.com/token"
scopes    = ["https://www.googleapis.com/auth/calendar.readonly"]
```

### 2.2 `gives` names a shared kind

A window asks for `calendar`, not for Google. It then works with any
calendar connected, and with several at once. The host defines each kind's
fields and checks records against them. Start with one:

`calendar`: `id`, `calendar`, `title`, `start`, `end`, `all_day`, `zone`,
`place`, `people`, `status`, `url`. Repeats are expanded by the connection
within the window it syncs.

`events` (built, [docs/events.md](../docs/events.md)): `at`, `source`, `state`
(`fail`, `fire`, `ok`, `run` or `info`), `title`, `thing`, `text`, `times`,
`url`, and what is wrong now worked out from them. GitHub Actions, Grafana,
Cloudflare, ntfy and webhooks give it.

`mail`, `tasks` and `contacts` follow only when a connection needs them. A
connection may also keep records of a kind of its own, read by its own
mods alone.

### 2.3 `auth`: the host signs in, the plugin never holds the token

The host opens the browser, takes the answer on a loopback address (PKCE),
keeps tokens in the keyring and refreshes them. The plugin makes requests
with `auth = "<account>"`, and the host adds the header, only for hosts in
`[http]`. A plugin cannot leak a token it never had. API keys and app
passwords go the same way: typed into the host's form, never through a mod.

### 2.4 `records`: data the host can query

An SQLite file per connection beside `storage`'s, written in batches with
the sync cursor in the same transaction, so a crash never leaves the two
apart. It indexes time and text (FTS5). Reads run off the main thread.

- **Cache or kept.** Service data is a cache: it may be deleted and
  fetched again, and stays on this computer. What a plugin makes itself is
  *kept*, and never dropped to save room.
- **Room** is declared in the manifest and shown to the user.
- **Stale is said.** When a sync fails, the last good data stays, with its
  age. Failures back off. An expired sign-in stops retrying and asks.
- **Disconnect** signs out and offers to delete the data. Removing the
  plugin does both.

### 2.5 Who may read

(Built for calendars and events. Events come from several connections, so one
question covers the kind and Settings turns any source off for any reader. A
window is asked for in the app's own dialog, which no
mod can draw or answer. The agents are asked for on a card in the chat, which
only the mods named in the provider's `askers` can answer, and none while an
installed package replaces a component of the app's. The answers are in
the app's state folder, and Settings changes them. A yes is kept with the
window's folder, not only its name, as a later window may get the same number.)

Connected data is never put in `app`. A mod asks the host with a query (a
kind, a date range, words, a limit) and hears the answer, again when it
changes. The first time, the user is asked: "Let *Week planner* read your
calendars?" The answer is kept per mod and kind.

Two risks to settle before mail:

- **A window can show a web page**, so a window that reads private data
  can send it out. A window with a grant should load no web content.
- **An invitation or an email is written by a stranger**, and an agent
  reads it. Tool answers mark it as data, and no write goes out without
  the user's click.

Reading through the agent also sends what it reads to the model's company.
The question must say so.

This belongs with the plugin permissions work (`worktree/fair-deer-c020`):
one permission model, not two.

### 2.6 The agent

One MCP server, `moonframe mcp connections`: `list`, and `query` with the
same arguments a window uses. In Simple, "what is my week like?" with
nothing connected shows a **Connect a calendar** card in the chat. The
brief tells the agent to build windows on queries, so a window stays
current, instead of copying events into its file.

## 3. Which calendars first

| Source | Sign-in | Notes |
| --- | --- | --- |
| **This Mac's calendars** (EventKit) | macOS asks once | iCloud, Google, Exchange: whatever Calendar has. Built into the app like `location`, since a sandboxed plugin cannot call it. macOS and app bundle only |
| Calendar link (`.ics`) | none | Smallest real plugin. Read-only, every platform |
| Fastmail, iCloud, any CalDAV | app password | Needs the two extra HTTP methods. Moonmail has the parsers |
| Google | OAuth | Needs an OAuth client that Google has verified; Moonmail imports the user's own |
| Microsoft 365, Work IQ | OAuth | Work tenants often need an administrator's consent |

## 4. Steps

Each is one pull request that is useful alone.

1. **This Mac's calendars** (built). The `calendars` provider over
   EventKit, the question per window and for the agents, the tool
   `calendar_events`, and `calendar-window` in Simple. No `records` yet:
   macOS already stores and indexes these events, so a copy would only be
   one more place for them to leak from or go stale.
2. **Settings and the Connect card** (built). `moonframe-connections` has a
   `Service` (what is connected, and what the user does to it) and asks the
   user. Moonframe draws them: Settings with a list, details and a switch
   per reader, and one question in the chat. An app with a server of its own
   (Moltis keeps its accounts there) implements `Service` over it and keeps
   nothing twice.
3. **MCP servers as connections.** Simple keeps MCP servers of its
   own (`plans/simple-mcp.md`), and signs in to them itself. What is left here is to
   list them in Settings as a `Service` over the same list, not a second one.
4. **Connections as plugins.** `records` and the `calendar` kind, which
   step 1's provider then reads beside EventKit, so a window needs no change.
   `[connection]` in the manifest, last sync and sync now in Settings, and
   the `.ics` plugin as the example to copy.
5. **Sign-in.** `auth` in the host with cool-wood's components, the CalDAV
   methods, then Fastmail. Google once its client is settled.
6. **Mail**, once 2.5's two risks are closed.
7. **Events** (built). The `events` provider: pushes over ntfy and a Sheprd
   relay, each service read back for what they missed, GitHub with the account
   already signed in to. Its sources are connected on the same page as
   accounts, and `console-window` shows them.
8. **Writes** (accept, create, send): each confirmed by the user, and
   listed in a log.

## 5. Decided, and to decide

1. **First source**: this Mac's calendars.
2. **Where a connection lives**: per app; each app asks. The store's layout
   should still allow sharing one later.
3. **Moonmail** (open): leave it on its own code (proposed) until step 6.
