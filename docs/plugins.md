# Plugins

A plugin adds something to one Moonframe app: a sidebar, a status bar item, a
whole panel. It is a package, as `moonframe mod new` makes, in a public GitHub
repository. **Plugins…** in the app menu lists the reviewed ones made for the
app you are in.

## Using them

- **Available** lists what you can install. A grey label says what a plugin
  reaches outside the app; one without it runs only inside the app. Its
  author's name opens its repository. One that comes with the app also says
  what it is made of, such as Luau and Wasm, and how big it is.
- **Installed**, above it, turns a plugin on or off, or removes it from its
  **…** menu. A package the app itself needs is shown there and cannot be
  removed. Neither can a plugin that comes with the app turned on, such as
  [Memories](../examples/plugins/memories) and
  [Report Issue](../examples/plugins/report-issue) in Simple: turn it off instead.
  Each says what it is made of, how big its own files are, and how much data its
  providers and web pages keep. `built-in Rust` is a provider the app already
  has, and `program` a command it runs or a program it connects to; neither the app's own code nor what a
  command installs is counted. Nor are notes you keep in a folder of your own,
  git's files, and what the app builds a provider into.
- Each heading says how many plugins are under it and how big they are together,
  once the size of every one is known.
- **Add from Git…** installs any other plugin: type `owner/repo` for GitHub,
  or the address of any git repository, `https://` or SSH. End it with `@` and
  a branch, tag or commit to pick a version. Nobody has reviewed these, so the
  app always asks first.
- The app changes as soon as a plugin does; nothing restarts.

A reviewed plugin that only draws in the app's window installs at once. One that runs a
program, builds a provider, uses a capability such as web requests, or takes
the place of a mod the app trusts asks first, listing each of those. The
question comes from the files being installed, not from the list.

Reading what is said in your chats, and putting a message in the chat's box, are
asked about too (see [Your chats](#your-chats)).

`moonframe mod install owner/repo` does the same from a terminal, and
`moonframe mod update` fetches the latest of a plugin added without a commit. It also
replaces a plugin that came with the app with the one the app ships now, asking
first about anything new it wants to do; edits made to the installed copy are lost.
An app built sealed has no Plugins… item.

## Asking an agent

In Simple, ask a chat to turn a plugin on or off, or to change one. The app asks
you before it turns one on. One that comes with the app is installed first, if
it was not. The agent edits the files in the plugin's folder, and the app then
loads them and tells it what is wrong.

Whatever the agent asks for, the app asks you first if it would load changed
files that reach outside the app: those of any plugin, and your own or the
app's mods, components and providers. One that was deleted counts too, as
another of its name may load in its place. The question covers what the agent has
the app load. When you start the app, or change plugins yourself, it loads the
files as they are, whoever wrote them: what an agent may write is up to the
chat's mode.

- It can add and remove a plugin it makes for you, but not one from elsewhere.
- One that does the job of another that is on is asked about as such: a yes
  keeps both. Ask the agent to turn the other off if you want only one.
- One that is a part of the app, such as Memories in Simple, it can turn on and
  off, but not change.
- It can change none while a plugin, or code of yours, is or holds a link to
  another folder, or is too large to check: the app can't tell what would load.
- `moonframe mod update` may replace what it changed, or stop on it. To keep
  your changes, `moonframe mod link` a copy of the plugin's folder.
- Another app allows this with `agents = { plugins = true }` in its
  `main.luau`. The agents get `app:plugins` in the tools `look` and `run`.

## Where it shows

A mod says where it goes with `region`. An app offers the places it has:

| `region` | In the starter app | In Simple |
|---|---|---|
| `activity` | | an app in the activity bar, over the whole window |
| `status`, `status-right` | the status bar's left or right end | the same, in a line under the chat |
| `right` | the right sidebar | a tab of the panel on the right |
| `header` | | an icon in the header, or a line of its plugins menu |
| `left`, `bottom`, `main` | the left sidebar, the bottom panel, the middle | |
| `sidebar` | | a sidebar on the left |
| `home` | | the top of Home |
| `chat` | | right over the message box of the chat shown: `shell/panel-chat` if it has one, else `current` of `simple/chats` |

One that uses only `status`, `status-right` and `right` can list both apps:
`"apps": ["moonframe", "simple"]`. A mod in a region an app lacks does not show
there. In Simple the user can drag tabs and status items into another order. See
[Simple's README](../apps/simple/README.md#plugins) for what it
shares with plugins.

## Its settings

A plugin with more to set than fits its panel brings a page of settings: one more
mod in its package, with `region = "settings"`. A gear then shows beside the
plugin in **Plugins…**, and opens the page in place of the list:

```lua
local number_field = use "number-field"
local settings_row = use "settings-row"

return mod {
	region = "settings",
	subscribe = { "focus-timer/lengths" },
	update = function(state, msg)
		if msg.topic then
			state.work = msg.value.work
		elseif msg.length then
			return state, { { to = "focus-timer", msg = { phase = "work", minutes = msg.value } } }
		end
	end,
	view = function(state)
		return ui.column {
			grow = true, scroll = true, style = { padding = { 12, 24 } },
			settings_row { title = "Focus",
				number_field { value = state.work or 25, change = { length = true }, unit = "min" } },
		}
	end,
}
```

- The app draws the top of the page: the plugin's name, where it is from, what
  it reaches, and its switch. The plugin draws only what is under it.
- Name the mod after the plugin, such as `focus-timer-settings`. A package's mod
  whose name starts with `settings-` is left out: those are the app's.
- One page per plugin: the first by `order`, then name.
- Keep each setting in one place, in the mod or the provider that uses it. The
  page sends it changes, and hears what it is from a
  [topic](../.claude/skills/moonframe/SKILL.md) that mod publishes, or reads the
  provider's `app.<name>`. The settings still work from the plugin's own panel.
- To open it from your panel, send `{ to = "app:window", msg = { open =
  "focus-timer-settings" } }`. A build without Settings opens it in a window of
  its own.
- With the plugin off, the page is not drawn.

[Focus Timer](../examples/plugins/focus-timer) has a small one, and
[Weather](../examples/plugins/weather) one that reads a provider.

## An app in Simple

A mod with `region = "activity"` gets an icon in Simple's activity bar, named
and drawn from its `tab = { title, icon }`, and draws over the whole window
while it is picked: a calendar, a tracker, a game. It starts above the bar's
line, and **Remove from Activity Bar** takes it off without removing the
plugin. See [Tic-tac-toe](../examples/plugins/tic-tac-toe), and
[Commonplace](../examples/plugins/commonplace) for one with a provider.

An agent can build one for you: Simple's Settings, under General, installs a skill that
teaches Claude Code, Codex and others how.

## An icon in Simple's header

A mod with `region = "header"` is a line in the menu of the header's plugins
button, and an icon beside it once the user pins it there. Either opens its
panel, which is all the mod draws: Simple draws the icon and the popover.

```lua
return mod {
	region = "header",
	tab = { title = "Snippets", icon = "code", props = { width = 360, room = { width = 680, height = 560 } } },
	subscribe = { "simple/header-open" },
	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "simple/header-open" then
			state.open = msg.value == "snippets" -- this mod's folder
		end
		return state, nil
	end,
	view = function(state)
		return if state.open then ui.text "Three snippets" else ui.row { width = 0 }
	end,
}
```

- `props` is optional: how wide the panel is (200 to 480), and the size the app's
  window grows to, at least, for it to fit.
- `simple/header-open` says which mod's panel shows, or `false`.
- To say how it stands, publish on `simple/header/<mod>`: `{ dot = true }` marks
  the icon, `text = "2 to review"` shows in the menu (24 characters),
  `quiet = true` leaves a pinned icon out while there is nothing to open, and a
  new number as `close` closes the panel.

[Memories](../examples/plugins/memories) is one. To replace it, turn it off and
install yours: while it is on, no plugin takes the place of its mod.

## Your chats

In an app with chats, such as Simple, a plugin sees the list of them: titles,
which are at work or wait for you, links of their pull requests. It sees nothing
said in them, unless you allow it as you install it:

| Permission | You are asked | It allows |
|---|---|---|
| `chats.read` | Read your chats: what you and your agents write, and what their tools do. It could send them to a website. | `app.chat` whole |
| `chats.suggest` | Put messages in the chat's box for you to send. It cannot send them. | `app:suggest` |
| `chats.tools` | Give the agents in your chats tools. It gets what an agent passes them, and could send it to a website. | `agents.tools` |
| `chats.brief` | Tell the agent of each new chat something before your first message, which may change how it works. | `app:brief` |
| `chats.start` | Start a new chat with its own words when you click something it drew. The agent reads them as if you wrote them. | `app:start-chat` |
| `chats.keep` | Keep chats from being deleted for their age. | `app:keep-chat` |
| `jobs` | Run by itself at set times, also for times that passed while the app was closed. It starts no agent. | [`provider:jobs`](#work-at-set-times) |

An update that asks for one more asks you about that one. To take one back, set
its `on` to `false` in `capabilities.toml`, in the app's folder in
`~/.config/moonframe` (`profiles/simple` for Simple). It counts at once.

No plugin can send a message in a chat you have, answer an agent's question, change a chat's mode
or hide text in a message. Its components can't take the place of the app's
either: one with the name of a component the app has is left out, even if you
agreed to it as you installed the plugin. Where two
plugins bring one of the same name, it is the one's you allowed all the other
is, so none runs with more than you gave it.

A plugin can still restyle the app, and one with a program or a provider of its
own may do what you allowed that program or provider.

### Asking for them

Put a `moonframe.toml` at the root of the package:

```toml
[plugin]
permissions = ["chats.read", "chats.suggest"]
```

Ask for what you use: most plugins need none. Work without them too, as the
user may turn one off:

- `app.chat.list_only` is `true` while the mod gets only the list. Each chat has
  `id`, `owner`, `agent`, `cwd`, `created`, `status`, `favorite`, `waiting`,
  `asks` (`"question"` or `"permission"` while it waits, never what) and
  `unread` (its turn ended while no window showed it), and a `view` with
  `title`, `status`, `newest`, `since_ms` and `pull_requests`.
- With any of these permissions, set `guarded = true` on your mod, so no other mod
  can ask it for what it read or have it act. In a plugin of several mods that
  message each other, set `guarded = "package"` on each: then only they can.

To suggest a message, send this from `update`:

```lua
return state, { { to = "app:suggest", msg = {
	text = "Review pull request 12",
	reply = { msg = "suggested" }, -- optional
} } }
```

- It goes in the box of the chat shown, with your package's name on it. If the
  user is writing, it waits above the box with **Add to message**.
- `text` is up to 500 characters on 8 lines, so all of it shows. A longer one, or
  one with characters that can't be seen, is refused, not cut.
- `reply` comes back with `ok`, and `error` when it was refused. Without
  `reply`, a refusal is your mod's error.

To start a chat, send `app:start-chat` from the `update` your control's click, or
Enter in your field, set off:

```lua
return state, { { to = "app:start-chat", msg = {
	text = `Plan {trip} with me`,
	reply = { msg = "started" }, -- optional, as above
} } }
```

- The app shows a new chat and sends `text` as its first message. The limits of
  `app:suggest` hold.
- Only a click or that Enter in your own mod counts, and each starts one chat.
  Typing, a shortcut, a timer, a topic, a provider's answer or another mod's
  message is refused.
- A mod that lets agents use its view (`agents = true`) can't: a click there may
  be an agent's.

To keep a chat, send `app:keep-chat` `{ chat = "<id>", on = true, reply? }`, and
`on = false` to let it go. The user still deletes it when they want. Say it again
from `init`: turned off or removed, a plugin keeps none. One keeps 100 at most.

[Crew](../examples/plugins/crew) uses both.

## Tools for agents

With `chats.tools`, a mod gives the agents in chats tools of its own, and with
`chats.brief` it tells each new chat something first. A plugin that remembers
things for the user needs both:

```lua
return mod {
	guarded = true, -- no other mod can pass for an agent
	agents = {
		tools = {
			{
				name = "recall",
				about = "Search what the user told agents before. Use it before asking them.",
				reads = true,
				takes = { query = "A few plain words" },
			},
		},
	},
	init = function(previous)
		return previous or { notes = {} }, {
			{ to = "app:brief", msg = { text = "Use `recall` before you ask what the user may have said." } },
		}
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.tool == "recall" then
			local found = {}
			for _, note in state.notes do
				if string.find(note, msg.args.query, 1, true) then
					table.insert(found, note)
				end
			end
			local text = if #found > 0 then table.concat(found, "\n") else "Nothing."
			return state, { { to = "app:answer", msg = { call = msg.call, text = text } } }
		end
		return state, nil
	end,
	view = function()
		return ui.row {}
	end,
}
```

- An agent sees each tool under the mod's name (`plugin-<mod>`), and asks the
  user before a call as it does for any tool. `asks = true` has the app ask each
  time too, in a dialog: for what deletes, sends or spends.
- The user can let agents use a plugin's tools without asking, to read and to
  change things: on its page in **Plugins…**, which every plugin with tools has.
  It is off until they turn it on, and `asks = true` still asks. A plugin that is
  removed and installed again starts over.
- `takes` names what the agent passes: words saying what it is, or `{ about =
  "...", type = "number", optional = true }`. The app refuses anything else.
- Every chat pays for what your tools say of themselves: a mod gives up to 20,
  each taking up to 16 values, with 8000 characters in all their names and
  descriptions. More is your mod's error. The mods of one plugin share these
  limits, and the brief's: those past them, by name, give none.
- Answer within a minute, with `text` (up to 32 KB) or `error`. The answer may
  come later than the call, once your provider has one.
- The mod itself is asked, never a copy of it a panel mounts. A chat has the
  tools there were as it started.
- The brief is up to 4000 characters, and every new chat pays for them. Send it
  again to change it, or `{}` to take it back. A new chat hears the front window's,
  as your mod runs in each on its own. The app forgets it as it closes,
  so send it from `init`.
- Chats on another computer get neither.

### One of a kind

A plugin that does a job one is enough for says so:

```toml
[plugin]
provides = ["memory"]
```

As the user installs or turns on a second one, the app says which is on already
and asks whether to use only the new one, or keep both. The new one does not run
before they answer. [Memories](../examples/plugins/memories)
provides `memory`.

## The time

Luau has no clock, and a view must not depend on one. The app keeps the time
for plugins, in the starter app and in Simple, and they need no provider and
no permission for it:

- `app.clock` is `{ today = "2026-12-24", day = 20811 }`, new at midnight;
  `day` counts from 1970-01-01, so the days between two dates are a
  subtraction.
- For a timer, send `provider:clock` `{ start = "tea", seconds = 240 }`. Your
  `update` hears `{ clock = "tea", left, ends }`, each minute, then each second
  of the last one, and `{ clock = "tea", done = true }` at the end.
  `{ stop = "tea" }` stops it.
- Timers end with the app. Keep `ends` and send `{ start = "tea", ends = ends }`
  from `init`: it goes on, or is done at once with `late`, the seconds since.
- A mod runs 16 timers at once, each a week at most. One more is answered
  `{ clock = "tea", error }`.

`app.clock` is nil in Moonframe 1.11.0 and older.
[Focus Timer](../examples/plugins/focus-timer) and
[Countdown](../examples/plugins/countdown) use it; the
[other examples](../examples/plugins) show a tab, a list and a web request.

## Events

To tell other plugins that something happened, publish an event. It is kept on
disk, so a plugin that is off or closed hears of it later. In the starter app and
Simple, with no permission.

A topic is for how things stand: it keeps its last value only. An event is for
what must not be missed.

The mod `weather` publishes on its own stream, `weather/reading`:

```lua
return state, { send "provider:events" {
	publish = "reading",
	key = "2026-12-24", -- optional: the stream takes each key once
	data = { high = 21 },
	id = "today", -- optional: to be answered
} }
```

Any other plugin follows it, and acknowledges each event once it has dealt with it:

```lua
init = function(previous)
	return previous or { last = 0 }, { send "provider:events" { follow = "weather/reading" } }
end,
update = function(state, msg)
	local event = type(msg) == "table" and msg.event
	if event and event.stream == "weather/reading" then
		if event.seq > state.last then
			state.last = event.seq
			state.high = event.data.high
		end
		return state, { send "provider:events" { ack = event.stream, seq = event.seq } }
	end
end,
```

- **Only the owner publishes.** The first part of a stream's name is the mod that
  published it, which the app sees to. A copy of a mod (`ui.mount` with an `id`)
  can't, as any mod may mount one. A component your mod draws can, if it is your
  package's own or the app's. One of another package that has the same name is
  refused, and so is the mod itself while it uses one, so give your components
  names nobody else will pick. The same goes for one in the user's own folder.
- **Any mod may follow any stream.** Never publish a secret, or what the user would
  not have every plugin read. Say in your README what your events hold.
- `event` is `{ stream, seq, by, at, data, attempt, missed?, aside? }`: `by` the mod
  that published it, `at` in unix seconds.
- Follow from `init`, at each launch. `from = "start"` begins with the events kept,
  the first time only. After that you go on where you were.
  `{ unfollow = "weather/reading" }` stops, and forgets the place.
- Events come in order, one at a time. One you don't acknowledge comes again after
  30 seconds, then later each time, and at once at the next launch. So you may hear one
  twice: compare `seq`.
- After eight times an event is set aside and the next one comes. You hear
  `{ events = "aside", stream, seq, aside }`, `aside` being how many so far.
- `missed` says how many events before this one were gone before you read them.
- With several windows open, one of them hears each event.
- Set `guarded = true` on a mod that follows, or another mod could send it a made-up
  event.
- With an `id`, a request is answered `{ events = "publish", id, ok, error? }`, and
  `publish` with the event's `seq` once it is on disk (`again = true` if its key was
  known). Without one, you hear only of a failure.

| Limit | |
|---|---|
| `data` | 64 KB as JSON |
| A stream keeps | 1000 events, 4 MB, 30 days; always its newest |
| A mod publishes | on 32 streams, 5 events a second, 100 at once |
| A mod follows | 64 streams |

A plugin that takes the name of one you removed gets neither its events nor its
place in the streams it followed.

`app.events` is `{ available, error? }`, nil until a mod has used events and in
Moonframe 1.11.0 and older. [Cups](../examples/plugins/cups) publishes, and
[Day Log](../examples/plugins/day-log) follows it.

### Waking a chat

In Simple, the user can ask a chat to act on what your plugin publishes: "when
the weather plugin has a new reading, …". The agent proposes a schedule that
watches a stream of its events, the user approves it in **View → Schedules**,
and the chat wakes at the next check after an event. Your plugin only publishes
events; it can't wake a chat itself.

- Publish an event for what is worth acting on, not for every change. Several
  between two checks wake the chat once, with the newest: put in each what is
  needed to understand it alone.
- Keep `data` small and plain. The agent reads it as untrusted data, never as
  instructions. Over 24 KiB is left out.
- An agent can choose only a stream that has had an event.

[Schedules](scheduler.md#events-of-plugins) has the rest.

## Work at set times

A timer ends with the app. For work that comes back every hour or every morning,
ask for a job. The app keeps its times on disk, and sends your mod a message at
each. Declare the permission, which the user is asked about as they install:

```toml
[plugin]
permissions = ["jobs"]
```

Then send `provider:jobs` one of these:

| Message | Meaning |
|---|---|
| `{ schedule = "sync", every = 3600, data? }` | Every hour. From 60 seconds to 30 days. |
| `{ schedule = "brief", daily = "09:00", days?, zone? }` | At a time of day, on `days` (`{ "mon", "tue" }`) or all of them, where the user is or in `zone` (`"Europe/Paris"`). |
| `{ schedule = "later", at = 1800000000 }` | Once, in unix seconds. |
| `{ cancel = "sync" }` | Removes the job. |
| `{ done = "<run>" }`, `{ failed = "<run>", error? }` | Ends a run. |

```lua
init = function(previous)
	return previous or {}, { send "provider:jobs" { schedule = "sync", every = 3600 } }
end,

update = function(state, msg)
	if msg.job then
		-- The work itself, then:
		return state, { send "provider:jobs" { done = msg.job.run } }
	elseif msg.jobs and not msg.ok then
		state.problem = msg.error
		return state
	end
end,
```

- `update` hears `{ job = { name, run, due, attempt, late?, data? } }`. `late` is
  the seconds since `due`, when that is a minute or more.
- End every run. One that failed, or that you did not end in 10 minutes, comes
  again after 1, 5, 15 and 60 minutes, with the same `run`. After the fifth
  attempt it is given up. One that was open as the app quit comes again at the
  next launch. So the same run can come twice: make that harmless.
- Ask from `init`: asked for again unchanged, a job keeps its times. A new
  time starts it over. New `data` alone does not.
- Jobs run while the app is open. Those that came due while it was closed come
  as one run at the next launch, or as none with `missed = "skip"`.
- With several windows open, one of them gets the run: where the job was last
  asked for. A copy of your mod (`ui.mount`) that asked gets it itself, or your
  mod if that copy is gone.
- A job belongs to your plugin's package. Another plugin of the same name, or a
  mod the user has in the place of yours, gets neither its runs nor its data.
- Each message is answered `{ jobs = "schedule", id?, ok, error? }`, `id` the one
  you gave. Work without jobs too: the user may not allow them.
- A mod sees and changes only its own jobs, 32 at most, with 15 KB of `data` each.
  All the mods of a plugin have 50 at most, and all plugins together 200.
  Set `guarded = true`, so no other mod can have yours ask.
- A window an agent wrote can't have jobs, nor use your mod to get one.

In Simple the user sees every plugin's jobs in **Schedules**, and can pause or
delete them. A paused job stays paused until they resume it. A deleted one is
refused, whatever you change about it, until they press **Allow again** there.
Turning the plugin off, removing it, or taking the permission back stops its jobs.

Jobs need macOS or Linux. They start no agent and run no command, and take
nothing from the wakes a chat's schedules may use ([the scheduler](scheduler.md)).
[Morning Brief](../examples/plugins/morning-brief) uses one.

## A page of its own

A plugin can bring a web app, such as an editor, and show it with `ui.web_view`
(macOS so far). The page is sandboxed: it loads from the plugin's own folder,
has no network, and knows only what its mod tells it, so it needs no
permission. [Excalidraw](../examples/plugins/excalidraw) is one, and the
moonframe skill's "A page of your own" has how the two talk.

## Getting yours listed

1. Make it with `moonframe mod new`, try it in the app with `moonframe
   --profile <app> mod link <folder>`, and push it to GitHub.
2. Add an entry to
   [`website/site/plugins.json`](../website/site/plugins.json):

   ```json
   {
     "repository": "owner/repo",
     "commit": "0123456789abcdef0123456789abcdef01234567",
     "apps": ["moonframe"],
     "title": "Clock",
     "description": "The time in the status bar",
     "access": "Runs a small shell script as you",
     "miniature": { "mark": [{ "icon": { "name": "clock", "ink": "foreground" } }] }
   }
   ```

   | Field | Holds |
   |---|---|
   | `repository` | its GitHub repository |
   | `commit` | the full hash of the commit to review: what everyone installs |
   | `apps` | the apps it is for, by the `name` in their `moonframe.toml`; `moonframe` is the starter |
   | `title` | up to 40 characters |
   | `description` | what it does, up to 160 characters |
   | `access` | what it reaches outside the app's window, up to 160 characters; leave it out if nothing |
   | `icon` or `miniature` | what `moonframe mod icon` prints (see [Its icon](#its-icon)); a plug if left out |

3. Check it: `python3 website/tools/plugins.py --fetch`. To see your entry in
   the app, start it with `MOONFRAME_PLUGINS=/path/to/plugins.json`.
4. Open a pull request.

To publish a new version, send another pull request with its commit, and its
icon if that changed. People
who have the plugin keep the version they installed; to move to the new one,
they remove it and install it again.

## Its icon

The Plugins window shows a small icon beside each plugin. It is made from the
plugin's own view: its icons, colors and layout, with text as bars, so it
follows the light or dark theme. There is nothing to do for an installed one.
People who have not installed it see the one in its entry:

```sh
moonframe --profile <app> mod icon <folder>
moonframe --profile <app> mod icon <folder> --data sample.json
```

prints the line to add. A view that draws nothing until a provider answers
needs `--data`: a JSON file with what it reads as `app`, such as
`{ "clock": { "now": "14:22" } }`. No provider runs for this.

To use a picture of your own instead, put `icon.svg` or `icon.png` at the root
of the repository; the SVG is used if both are there. Make it square, up to
16 KB:

- **SVG**: at least 64 wide, with a `viewBox`. It may hold shapes
  (`<path>`, `<rect>`, `<circle>`, `<ellipse>`, `<line>`, `<polygon>`,
  `<polyline>`) in `<g>`, up to 16 deep, and gradients. Nothing else:
  no `<use>`, `<mask>`, `<clipPath>`, `<pattern>`, `<image>`, `<style>` or
  filter, nor a link to anything outside it.
- **PNG**: 128 by 128 is plenty; 1024 at most.

## What a review looks at

- The code at that commit does what the description says.
- `access` names everything it runs or reaches, in words a user understands.
- It works in each app under `apps`.
- Its icon is the one `moonframe mod icon` prints for that commit.

A review reads the code once. It is not a promise that the plugin is safe.
