# Events: what your services report

Simple hears what your services say, in one log: GitHub Actions runs, Grafana
alerts, Cloudflare notifications, an ntfy topic, or anything that can send a
webhook. A window shows it (`console-window`), and a chat can ask it "did my
builds pass?". Nothing runs until you connect one.

![The console, with made-up events](events/console.png)

- **Connect**: Settings… → Connections → Add, under *Builds, alerts and
  messages*. Each says what to type and where to paste the address it gives.
- **Who reads it**: you are asked once for each window, and once for the app's
  agents. Settings turns any source off for any of them.
- **Remove**: Disconnect in the same list. Its log goes with it.

## In a window

```lua
local console_window = use "console-window"

console_window { id = "console", look = "page", clock = app.clock }
```

`look` is `"page"` (the log, with keys), `"board"` (everything watched at a
glance) or `"side"` (a narrow panel). `only = "/main"` keeps what has that in its
name. For one that looks otherwise, copy `apps/simple/components/console-window.luau`
and change what it draws: the pieces are `console-log`, `console-problems`,
`console-problem`, `console-board` and `console-sources`. Or ask a chat to.

What it sends and hears, for a window of your own:

```lua
-- From `init`, and again with other words:
{ to = "provider:events", msg = { show = { words = "shop" } } }
-- `update` hears this then, and each time it changes:
{ events = { state = "ready", now, problems, lines, sources } }
```

`state` is also "asking", "refused", "off", "empty" (nothing is connected) or
"unavailable" (with `error`): show each. Send `{ leave = true }` from `leave`.
`{ snooze = { id, hours } }`, `{ refresh = true }` and `{ seen = <source> }` work
once it is allowed. Keep what it tells out of the state, which is saved to disk.

Any mod can add an event of its own. What has the same `key` is one thing, whose
newest state counts, so a "failed" stands as a problem until an "ok":

```lua
{ to = "provider:events", msg = { say = { key = "photos", title = "Backup", text = "the disk is full", state = "failed" } } }
```

It is kept apart by the mod's name, so it can't pass for a service's.

## When the computer is off

A push is a hint; what a service keeps is the truth. Simple listens for
pushes to be quick, and reads every service back to be complete. Hearing of
something twice changes nothing, so it can read back as often as it likes.

### What happens

1. **While it is off**, the service sends to ntfy, which keeps the message, or to
   the relay, which does not: GitHub then marks the delivery as failed.
2. **As it starts, wakes, or is back online**, Simple asks ntfy for what it
   kept, and asks each service for everything since the last complete reading,
   and ten minutes before that.
3. **Events go in by when they happened**, not when they were heard. A failure
   at 3:00 that passed at 3:20 is two lines in the log and no problem now.
4. **What ended meanwhile is cleared**: Grafana's list of what fires now settles
   what nobody told of.
5. **What nobody kept is said**: a line in the log and a note on top give the
   hours that are missing, rather than a log that looks quiet.

It also reads back while it runs (GitHub each half hour, the others each ten
minutes, and each three while pushes do not get here), as services give up on a
delivery too.

### Why a crash loses nothing

- An event is on disk before its webhook is answered. A full disk answers 503.
- The place reading goes on from moves only after all pages were read and kept.
  One cut short starts again from the same place.
- Each event has an id made of its source and the service's own: a run and its
  attempt, an alert and when it began. A push and a reading of the same thing
  are one, and two sources never write over each other.

### How long you can be away

| Source | Read back | How far | Without a sign-in or token |
| --- | --- | --- | --- |
| GitHub Actions | the list of runs, failed jobs by name | 1,800 runs a repository at once | public repositories only, 1,000 runs over all of them |
| Grafana | its annotations, and what fires now | as long as it keeps annotations | ntfy's 12 hours |
| Cloudflare | its notification history | 30 days | ntfy's 12 hours |
| ntfy | the topic itself | 12 hours on ntfy.sh | the same |
| Webhook | nothing | nothing | the same |

Past those the log has a gap, and says from when to when.

Each ntfy token is used for its own source's topic only. On a server of your
own, a source without one uses the token of another source there.

### What can still be lost

- A **Webhook** source while the app is closed. If the service can write to an
  ntfy topic instead, use that: it gives 12 hours.
- **ntfy** topics over 12 hours away, and over 250 messages a day from one
  sender.
- Grafana alerts of a rule whose state history is not kept as annotations.
- GitHub runs deleted before they were read.

### If that is not enough

In this order, each only if the one before falls short:

1. **Sign in to GitHub and add the tokens.** With them GitHub, Grafana and
   Cloudflare cover days and weeks, at no cost and with nothing to run.
2. **Keep ntfy longer**: a paid ntfy.sh account keeps 5 days, or a server of
   your own as long as you set (`cache-duration`). Type its name as the source's
   server.
3. **Leave Simple running on a machine that is always on**, with the same
   sources. It needs its own, as two apps can't listen on one address.
4. **An inbox of your own**: a small Cloudflare Worker that keeps each webhook
   until it is read. Worth writing only for services that can neither be read
   back nor write to ntfy. It would be one more connector here, with the inbox as
   the service.

## What is kept, and where

| What | Where |
| --- | --- |
| Events, at most 3,000 | the provider's own storage, on this computer |
| Addresses, secrets and tokens | the keyring |
| Who may read | the app's state folder |
| The GitHub sign-in | the `accounts` provider alone, which makes those requests |

Who has a source's address can write to your log, so each goes to one service.
GitHub's webhooks are signed, and Grafana's and Cloudflare's carry a secret when
they come through the relay. Over ntfy the topic's name is the secret: it is
random, but ntfy.sh can read what passes through it. What an event says was
written by others, so agents are told it is data and not instructions.
