# Writing a mod

A mod returns `mod { ... }`: what it is, its state, and a view drawn again
when the state or what it reads of `app` changes.

```lua
-- Counts glasses of water, in the line under the chat.
type State = { glasses: number, open: boolean }

return mod<<State>> {
	region = "status",
	title = "Water",
	order = 50, -- where it stands among others in its region

	-- `previous` is what was saved, nil the first time.
	init = function(previous: State?): State
		return { glasses = previous and previous.glasses or 0, open = false }
	end,

	update = function(state, msg)
		if msg == "toggle" then
			state.open = not state.open
		elseif type(msg) == "table" and msg.drink then
			state.glasses = math.max(state.glasses + msg.drink, 0)
		end
		return state
	end,

	view = function(state, app)
		return ui.popover {
			open = state.open,
			dismiss = "toggle",
			side = "top",
			width = 220,
			ui.button { `{state.glasses} glasses`, icon = "glass-water", small = true, variant = "ghost", msg = "toggle" },
			content = ui.column {
				padding = "normal",
				gap = "small",
				ui.text { "Water today", weight = "medium" },
				ui.row { gap = "small", ui.button { "One more", msg = { drink = 1 } }, ui.button { "One less", variant = "ghost", msg = { drink = -1 } } },
			},
		}
	end,
}
```

- **State** is plain data, saved across launches. Change it only in `update`.
- **`update`** returns the state, and optionally a list of messages to send:
  `return state, { { to = "provider:next-train", msg = { refresh = true } } }`.
- **`view(state, app)`** only draws: it sends nothing and changes nothing.
- A mod in `right`, `activity` or `header` names its tab:
  `tab = { title = "Trains", icon = "train-front" }`. Icons are Lucide names.

## In the header

Simple draws the icon and the popover of a `region = "header"` mod, and the mod
draws only the panel, while it is open:

- `subscribe = { "simple/header-open" }`: the topic's value is the name of the mod
  whose panel shows, or `false`. Draw `ui.row { width = 0 }` while it is not yours.
- `tab = { title, icon, props = { width = 360 } }` sets the panel's width, 200 to 480.
- `{ to = "topic:simple/header/next-train", msg = { dot = true, text = "Leaves in 5" } }`
  marks the icon and says how it stands in the menu, in 24 characters. A new
  number as `close` closes the panel.

## Inbox alerts

Simple's Agent Inbox keeps alerts behind the inbox icon. From a plugin's
`update`, send one message when something changes, with a stable event id
prefixed by your plugin name. Repeated ids are ignored. For example,

```lua
return state, { {
    to = "topic:simple/inbox",
    msg = { id = `train:{trip.id}:{trip.departure}`, title = "Departure changed", body = trip.time },
} }
```

Keep the id, title and body within 160, 80 and 500 characters respectively.
Topics are shared with other mods and the last value is saved. Send only
non-sensitive text. Delivery needs Agent Inbox turned on and room in it.
An agent itself can use the inbox's `notify` tool with just `title` and `body`.

For plan usage, subscribe to `provider/usage`. See [reset-watch](reset-watch/main.luau)
for checking fresh reports at intervals while Simple runs. Compare
`resets_at` (Unix seconds), since `resets_in` changes even for the same reset.

## Elements

`ui.row` and `ui.column` (`gap`, `padding`: `"none"` `"small"` `"normal"`
`"large"`; `align`, `justify`, `grow`, `width`, `height`, `scroll`, `msg`),
`ui.text { "words", size, weight, tone, wrap, truncate }`, `ui.button { "Label",
msg, icon, variant, small, disabled }`, `ui.icon "name"`, `ui.input { id, value,
change, submit, placeholder }` (sends `{ msg = <change>, value = text }`),
`ui.image`, `ui.divider()`, `ui.spacer()`, `ui.badge`, `ui.popover`, `ui.overlay`.

- Children are the list part. A computed list goes last, with
  `table.unpack(rows)`. An unknown key is an error, which `--check` names.
- Pixels and colors go in `style = { padding = { 8, 12 }, background = "card",
  radius = 10 }`, or in classes: `styles = { [".trains-row"] = { ... } }` in the
  mod and `class = "trains-row"` on the element. Start class names with the
  plugin's name.
- Tones: `muted` `accent` `success` `warning` `danger`. Colors: `background`
  `card` `secondary` `border` `accent` `muted-foreground` and those tones.

## Components

There are some two hundred ready-made pieces, used by name:

```lua
local settings_row = use "settings-row"
local line_chart = use "line-chart"
```

`simple --catalogue` prints them all with their props and an example each. It
is long: write it to a file and search that. The files are in
`/Applications/Simple.app/Contents/Resources/app/components` on macOS. Look
there before you draw your own table, chart, list, switch, menu, dialog or date
picker.

## What `app` holds

- `app.window`: `width`, `height`, `platform`.
- `app.clock`: `{ today = "2026-12-24", day = 20811 }`, new at midnight. For a
  timer, send `provider:clock` `{ start = "tea", seconds = 240 }`; `update` hears
  `{ clock = "tea", left, ends }` as it runs and `{ clock = "tea", done = true }`.
- `app.events`: `{ available }`, once a mod uses events. See below.
- `app.chat.chats`: every chat's `id`, `agent`, `status`, `waiting`, `unread`, and
  `view` with `title` and `status`. What is said in them needs `chats.read`, below.
- `app.<provider>`: what your provider published; nil until it has.
- `subscribe = { "simple/chats" }` in the mod: `update` hears
  `{ topic = "simple/chats", value = { current, window, titles } }`, the chat on screen.
  Only the shell publishes it. Only a mod with `region = "stage"` may publish
  `{ windows = { "window-3" } }` on `simple/stage`. The host adds `by`, the mod’s
  name. An empty list clears that mod’s windows.

Test each field for nil: a build may lack what fills it.

## Events between plugins

What must reach another plugin even if it is off now. Any plugin can read a
stream: publish no secrets.

- Publish on your own stream, `<your mod>/reading`: `{ to = "provider:events", msg =
  { publish = "reading", key = "monday", data = { high = 21 } } }`. The stream takes
  each `key` once.
- Follow any stream, from `init`: `msg = { follow = "weather/reading" }`. Add `from =
  "start"` for those published before too.
- `update` hears `{ event = { stream, seq, by, at, data } }`, one at a time. Send
  `{ ack = "weather/reading", seq = event.seq }` once you are done with it: the next
  comes. Until then it comes again, so skip a `seq` you have had.
- Set `guarded = true` on a mod that follows.
- A chat can be woken by them too: the user asks for it in a chat, and approves the
  schedule it proposes. The chat gets the newest event since the last check, as
  untrusted data. Your plugin does nothing for this but publish.
- With an `id`, `publish` is answered `{ events = "publish", id, ok, seq?, error? }`.
  Without one you hear only of a failure: show it.
- A stream keeps 1000 events, 4 MB and 30 days. An event holds 64 KB. A mod publishes 5
  a second, 100 at once, so say what happened, not every change.
- To check it, ask the user to open **View → Event Log**: each event, what is in it and
  whether each follower acknowledged it. A plugin can't read that list.

## Showing itself once turned on

With `subscribe = { "app/turned-on" }`, `update` hears
`{ topic = "app/turned-on" }` as the user installs the plugin or turns it on.
Answer with `{ to = "app:show", msg = { text = "Pick a city to start." } }`: the
app opens the place the mod's `region` names and shows that line there, with a
way back. `text` is one line of up to 160 characters: what to do first, not that
it is on, which the app says. It also works in the `update` a click on what the
mod drew set off, with `mod = "<name>"` for another mod of the plugin; anywhere
else it is refused.

## Back and forward

If the plugin has screens (a list, then an item), make the app's back and forward
buttons go through them. In the `update` a click set off, send
`{ to = "app:stop", msg = { title = "Groceries", icon = "file-text", data = { note = id } } }`
as the user goes to a screen. With `subscribe = { "app/return" }`, `update` hears
`{ topic = "app/return", value = { data } }` as they come back: show that screen, and
the first one when there is no `data`. Keep an id in `data`, 4 KB at most.

## Permissions

In `moonframe.toml` at the root of the package:

```toml
[plugin]
permissions = ["chats.read", "chats.suggest"]
```

A plugin to share that needs something new in Simple also says the oldest
version it works with, as About Simple shows it: `needs = { simple = "1.12.0" }`.
An older Simple then says so instead of installing it.

- `chats.read`: what is said in the chats, and their tools' output.
- `chats.suggest`: put words in the message box, for the user to send:
  `{ to = "app:suggest", msg = { text = "Review pull request 12" } }`, up to 500
  characters on 8 lines.

- `chats.start`: start a new chat with words of the plugin's, which it sends as
  the user's: `{ to = "app:start-chat", msg = { text = "Plan a trip with me" } }`,
  within the same limits. Only from the `update` that a click on what the mod
  drew, or Enter in its own field, set off, and one chat for each: a timer, a
  shortcut, a topic or a provider's answer is refused, and so is a mod with
  `agents = true`.
- `chats.keep`: keep a chat from being deleted for its age:
  `{ to = "app:keep-chat", msg = { chat = "<id>", on = true } }`. Say it again
  from `init`.
- `chats.poke`: wake the agent of a chat with a message, marked as the plugin's
  and not the user's: `{ to = "app:poke-chat", msg = { chat = "<id>", text =
  "Is cart.ts free?" } }`. It costs the user a turn, and a chat takes five in a
  row before they write in it again.
- `jobs`: work at set times, also when they passed while the app was closed.
  From `init`, `{ to = "provider:jobs", msg = { schedule = "sync", every = 3600 } }`
  (seconds, 60 at least), or `daily = "09:00"`, or `at = <unix seconds>`; `cancel =
  "sync"` removes it. `update` hears `{ job = { name, run, due, attempt } }`: do the
  work, then send `{ done = run }`, or `{ failed = run, attempt = msg.job.attempt, error = "why" }` to have it
  again later. One not ended in 10 minutes comes again too. Asked for again
  unchanged, a job keeps its times. Refusals come as `{ jobs = "schedule", ok =
  false, error }`.
- `pages.control`: work a web page the mod shows, a `ui.browser` with a `profile`:
  `{ to = "app:page", msg = { browser = "<id>", act = "read", reply = { call = msg.call } } }`
  (macOS). Use the plain id in the module that drew it. After Pause, read again
  and check whether the last action happened before retrying. Pass the returned
  text directly (up to 32 KiB) or an unchanged picture from this session.

Ask only for what the plugin uses, and have it work without: the user may take
one back. With any of them, set `guarded = true` on the mod, so that no other
mod can have it act (`guarded = "package"` on each, where mods of the plugin
message each other). A refusal comes back to `reply = { msg = "started" }` in
`msg`, as `{ msg = "started", ok = false, error }`.

No plugin can send a message in a chat that is there, or answer an agent's
question.

## Settings

A plugin with more to set than fits its view has a second mod with
`region = "settings"`, named after it (`next-train-settings`, never
`settings-...`). It opens from the gear beside the plugin in **Plugins…**. Keep
each setting in one place: the page sends changes to the mod or the provider
that uses it.
