# Plugins

A plugin adds something to one Moonframe app: a sidebar, a status bar item, a
whole panel. It is a package, as `moonframe mod new` makes, in a public GitHub
repository. **Plugins…** in the app menu lists the reviewed ones made for the
app you are in.

## Using them

- **Available** lists what you can install. A grey label says what a plugin
  reaches outside the app; one without it runs only inside the app. Beside
  each name is the repository it comes from, which a click opens, or `core` for
  one that comes with the app. A `core` one also says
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
  app always asks first. The address of a
  [plugin repository](#plugin-repositories) adds all it lists.
- The app changes as soon as a plugin does; nothing restarts.
- A newer version shows what is new and an **Update** button. See
  [Newer versions](#newer-versions).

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

## Newer versions

An installed app looks for them by itself: after it starts, at the plugins it
ships, as a new version of the app may bring new ones of them, and once a day at
the reviewed list. A run from source looks only when you open **Plugins…**.

- With **Update automatically** on, as it is at first, a newer version is put in
  place and a note says so. Not one that asks for more than you allowed, nor
  over files you or an agent changed: those wait for you to press **Update**,
  and what is new to allow is asked first.
- **Go Back to…**, in a plugin's **…** menu, returns to the version before, with
  any changes that were made to it. The one you left is still offered, but is
  not put in place by itself again.
- One added from Git is never looked at by itself. Use **Check for Update** in
  its **…** menu. Nobody reviewed the new version either, so the app always asks.
- One from a [plugin repository](#plugin-repositories) is updated by
  `moonframe mod update`, not from here.
- A linked folder is yours, and always current.

A plugin installed by a Moonframe without this counts as changed until its first
**Update**: the app can't tell whether it was.

## Plugin repositories

A plugin repository is one git repository, public or private, that holds
several plugins: a team's own, say. Add it with **Add from Git…** and its
plugins are listed under its name, each to install on its own. Adding it runs
nothing.

- For a private one, git on your computer must be able to fetch it. With SSH
  keys, use its SSH address, `git@github.com:acme/plugins.git`.
- Nobody reviewed these plugins, so installing one always asks, listing what it
  reaches outside the app.
- The list is fetched again as you open Plugins, if it is over ten minutes old,
  or with **Check for New Plugins** in the repository's **…** menu.
- **Remove Repository…** leaves the plugins you installed, which then get no
  updates.
- `moonframe mod update` puts newer versions in place, only of the plugins
  whose own folder changed, and leaves one whose installed files you or an agent
  changed. To update from the window, remove the plugin and install it again.

Each app keeps its own list. From a terminal, for Simple:

```sh
moonframe --profile simple mod install acme/plugins     # adds the repository
moonframe --profile simple mod install clock            # installs one of its plugins
moonframe --profile simple mod repositories             # what is added, and what each lists
moonframe --profile simple mod repositories remove github.com/acme/plugins
```

### Making one

Put each plugin in a folder of its own, up to four deep, with a `moonframe.toml`
that has a `[plugin]`, and push. That is all: the app finds them. The root itself
must not be a plugin, and as only its own folder is installed, a plugin can't use
files outside it, such as a shared crate.

For a large repository, add `moonframe-plugins.json` at the root, an index as
a package manager's: the app reads it in place of looking through the folders.
It also names the repository, says which apps it is for, and carries icons drawn
from the plugins' views. With it, only the plugins it lists are shown:

```
moonframe-plugins.json
clock/moonframe.toml
clock/mods/clock/main.luau
tools/tally/main.luau
```

```json
{
  "name": "Acme",
  "apps": ["simple"],
  "plugins": [
    { "folder": "clock", "title": "Clock", "description": "The time in the status bar" },
    { "folder": "tools/tally", "access": "Runs a small shell script as you" }
  ]
}
```

| Field | Holds |
|---|---|
| `name` | what the repository is called in the app, up to 40 characters; its address says it if left out |
| `apps` | the apps its plugins are for, such as `simple`; every app if left out |
| `plugins` | the plugins, each with the fields below |
| `folder` | where the plugin is, the only field it needs. The folder's own name is the plugin's: `a-z`, `0-9`, `-` and `_`, and no two alike |
| `title`, `description`, `access`, `icon`, `miniature` | as in [the reviewed list](#getting-yours-listed) |
| `moonframe`, `needs`, `permissions` | what the plugin needs of the app, from its `moonframe.toml`. An app too old for it shows it, but does not offer to install it |
| `apps` in a plugin | the apps for that one, in place of the repository's |

Rather than write it by hand, run this in the repository. It finds the plugins
and takes `title`, `description`, `access`, `moonframe`, `needs` and `permissions` from the `[plugin]` of each one's
`moonframe.toml`, and its icon from its files or its view. What you wrote for
the other fields stays:

```sh
moonframe --profile simple mod index
moonframe --profile simple mod index --check   # for CI: fails if it is out of date
```

Commit the file and push. An entry that can't be read is left
out of the list, not the others.

### Why it is fast

The app clones the repository one commit deep and without its files. To show the
plugins it reads the index alone, or without one, each plugin's `moonframe.toml`
and icon, fetched together. A plugin's other files come as you install it. The size of the repository and its history don't matter, as
long as its host supports partial clones, as GitHub and GitLab do; from another
it fetches the files of the last commit. The clone and the list are kept in
`~/.cache/moonframe/plugin-repositories`, so the list shows at once, also
offline.

## Asking an agent

In Simple, ask a chat to turn a plugin on or off, or to change one. The app asks
you before it turns one on. One that comes with the app is installed first, if
it was not. The agent edits the files in the plugin's folder, and the app then
loads them and tells it what is wrong. A plugin turned on this way can also
[show you where it is](#showing-itself).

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
| `header-start` | | at the left of the header, where Back and Forward is; needs `trail.show` |
| `left`, `bottom`, `main` | the left sidebar, the bottom panel, the middle | |
| `sidebar` | | a sidebar on the left |
| `home` | | the top of Home |
| `stage` | | beside a chat, as large as its own window: for the chats that mod names on `simple/stage` |
| `chat` | | right over the message box of the chat shown: `shell/panel-chat` if it has one, else `current` of `simple/chats` |

Only the shell publishes `simple/chats`. A mod in `stage` can publish
`{ windows = { "window-3" } }` on `simple/stage`. The host sets `by` to the
publishing mod’s name. Send an empty list to clear just your own windows.
Other regions cannot publish on this topic. Use the exact `window` key from
`simple/chats`. For a worktree chat without its own window, this is `chat-<id>`
and identifies a manual page only.

One that uses only `status`, `status-right` and `right` can list both apps:
`"apps": ["moonframe", "simple"]`. A mod in a region an app lacks does not show
there. In Simple the user can drag tabs and status items into another order. See
[Simple's README](../apps/simple/README.md#plugins) for what it
shares with plugins.

## Showing itself

Once turned on, a plugin can take the user to where it is, so nobody has to look
for it. In Simple, Crew opens Home on its faces, with a note: “Crew is on”, what
was opened, a line of the plugin's own, and **Back to chat**.

```lua
return mod {
	region = "home",
	title = "Crew",
	subscribe = { "app/turned-on" },
	update = function(state, msg)
		if msg.topic == "app/turned-on" then
			return state, { { to = "app:show", msg = { text = "Say one thing an agent should look after." } } }
		end
	end,
	-- …
}
```

- `app/turned-on` comes as the user installs the plugin or turns it on, in
  **Plugins…** or by asking an agent. Not as the app starts, nor from the
  terminal's `moonframe mod`.
- `app:show` opens the place of the mod's `region`: Home (also where a saved UI
  is the user's Home), its app, its tab of the panel on the right, the sidebar,
  or its panel in the header. For `status` and `chat` there is only the note.
- `text` is optional: one line, up to 160 characters. The app says itself which
  plugin it is and what it opened. The note stays until the user closes it or
  goes elsewhere.
- `mod = "<name>"` shows another mod of the same plugin.
- It works only in the `update` that `app/turned-on` set off, or the user's own
  click in that mod, or Enter in its field: a timer, a topic or a provider's
  answer is refused. So **Open** on a status item can bring up the plugin's
  app. On a click without `text`, no note shows.
- With `reply = { msg = "shown" }` your `update` hears `ok`, and `error` when it
  was refused. Without, a refusal is your mod's error.
- It needs no permission. Only Simple goes to its plugins so far: elsewhere
  `app/turned-on` never comes, and `app:show` is refused. Another app does by
  hearing `app/show`, `{ mod, region, title, text?, turned_on, by }`, in its
  `main.luau`.

## Going back to a screen

Simple's back and forward buttons go through chats, Home, apps and the places of
Earlier Chats. A plugin that has screens of its own adds them: say so each time
the user goes to one, with what you need to show it again.

```lua
return mod {
	region = "activity",
	subscribe = { "app/return" },
	update = function(state, msg)
		if msg.topic == "app/return" then
			-- No data: the first screen, before any stop.
			state.note = msg.value.data and msg.value.data.note
		elseif msg.open then
			state.note = msg.open.id
			return state, { { to = "app:stop", msg = {
				title = msg.open.title,
				icon = "file-text", -- optional: else the plugin's own
				data = { note = msg.open.id },
			} } }
		end
		return state
	end,
	-- …
}
```

- `data` is yours: anything a message can hold, up to 4 KB. Keep an id in it,
  not what the screen shows, which may have changed by the time they come back.
  If what it names is gone, show your first screen.
- `app/return` brings the same `data` back, only to the mod that sent it, and only
  the app can send it. Don't answer it with another stop.
- Send the stop from the `update` the user's click or key set off. One from a
  timer, a topic or a provider's answer adds no stop: it changes the title and the
  data of the one they are on. The same `data` twice is one stop.
- It counts while the mod fills the window: an app of the activity bar, a chat's
  own window or a saved UI. From a panel or off screen it is ignored.
- A screen is what the user would call one: a note, an issue, a folder. Not a
  menu, a filter being typed or how far they scrolled.
- A title shows on one line: line breaks become spaces, and what is past 120
  characters is cut. One with nothing to see is refused.
- Titles show in the buttons' menu, so the plugin that draws it reads them. No
  other plugin gets the titles or the `data`.
- To send stops needs no permission. In an app without such buttons, or with them turned
  off, it does nothing.

[Back and Forward](../examples/plugins/back-forward) draws the buttons, on from
the start. To replace it, turn it off and install a mod with `region =
"header-start"`, in a package with the permission `trail.show`: without it the
mod is not drawn, as the titles say where the user has been. It gets `props.trail`, `{ back, forward }`, each up to ten of
`{ n, title, icon, of? }`, the nearest first, and sends `app:go` with
`{ by = -1 }`, `{ by = 1 }` or `{ n = <a stop's> }`.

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

An agent can build one for you: Simple's Settings, under Plugins, installs a skill that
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

A shell can check `app.bundled_components["learn-year"]` before it calls
`use "learn-year"`. This table lists components that the app's trusted
packages supply to the shell. Turning off Memories removes its learning
components from the table. Installing a plugin with the same names does
not let its components run as part of Simple's shell.

## What an app keeps to itself

A provider whose data has `private = true` at its top, such as one that shares
the clipboard, is kept from installed plugins whole, and no permission changes
it. A plugin gets `app.<name>` as `{ private = true }`, hears nothing on
`provider/<name>`, and can't read what the app draws of it. In such an app no
plugin reads conversations either, `chats.read` or not. The app's own mods and
yours, in `~/.config/moonframe`, see it all.

An app built on the library can guard its own providers the same way and let
you decide, plugin by plugin: see [An app's own permissions](library.md#an-apps-own-permissions).
Such a permission is listed, asked about and taken back as those below. Until
you allow it, the plugin gets `{ private = true }`, and a message it may not
send is its mod's error.

## Your chats

In an app with chats, such as Simple, a plugin sees the list of them: titles,
which are at work or wait for you, links of their pull requests. It sees nothing
said in them, unless you allow it as you install it:

| Permission | You are asked | It allows |
|---|---|---|
| `chats.read` | Read your chats: what you and your agents write, and what their tools do. It could send them to a website. | `app.chat` whole |
| `chats.suggest` | Put messages in the chat's box for you to send. It cannot send them. | `app:suggest` |
| `chats.tools` | Give the agents in your chats tools. It gets what an agent passes them and which chat it is in, and could send both to a website. | `agents.tools` |
| `chats.brief` | Tell the agent of each new chat something before your first message, which may change how it works. | `app:brief` |
| `chats.start` | Start a new chat with its own words when you click something it drew. The agent reads them as if you wrote them. | `app:start-chat` |
| `chats.keep` | Keep chats from being deleted for their age. | `app:keep-chat` |
| `chats.poke` | Send a message to the agent of a chat you have, which goes to work on it by itself. The agent is told that you did not write it. | `app:poke-chat` |
| `jobs` | Run by itself at set times, also for times that passed while the app was closed. It starts no agent. | [`provider:jobs`](#work-at-set-times) |
| `trail.show` | Read the titles of the chats, folders and screens you go through, and take you back to them. It could send them to a website. | the region `header-start`, `app:go` |
| `pages.control` | Read, click and type in the web pages it opens, with the sign-ins made in them, and let agents do so. It could send what they show to a website. | `app:page` |

The question lists each with an icon, a short name and these words, whether you
install the plugin or an agent in a chat asks to turn it on. Enter alone never
agrees to an agent's: click, or pick a button with Tab first.

An update that asks for one more asks you about that one. To take one back, set
its `on` to `false` in `capabilities.toml`, in the app's folder in
`~/.config/moonframe` (`profiles/simple` for Simple). It counts at once.

Without `chats.poke`, no plugin can send a message in a chat you have; and no
plugin can answer an agent's question, change a chat's mode, or hide text in a
message. Its components can't take the place of the app's
either: one with the name of a component the app has is left out, even if you
agreed to it as you installed the plugin. Where two
plugins bring one of the same name, each plugin's own mods use its own; any
other mod uses the one's you allowed all the other is, so none runs with more
than you gave it.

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
  Both settings also keep the plugin's displayed text, including text drawn
  by child components, out of other packages' `app:text` requests, selections
  and picks. A provider in another plugin cannot inspect that activity through
  `moonframe.view`. These protections apply even when the activity appears
  inside another view.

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

To wake the agent of a chat, send `app:poke-chat`:

```lua
return state, { { to = "app:poke-chat", msg = {
	chat = "<id>",
	text = "Checkout tests asks: is cart.ts free?",
	key = "1", -- optional, echoed on shell/poked
	reply = { msg = "asked" }, -- optional, as above
} } }
```

- The agent gets `text` as a message, after the turn it is in, with words of the
  app's that say a plugin sent it and that it allows nothing the user had not
  asked for. The chat shows it as **Poke from** your package. What the agent does
  then asks as that chat's mode says, and costs the user a turn.
- The limits of `app:suggest` hold. No click is needed, so use it sparingly.
- One poke waits in a chat at a time, and after five in a row a chat takes no more
  until the user writes in it: two agents can't keep each other at work.
- `reply` says whether you may ask. Whether the chat was woken comes on the topic
  `shell/poked`: `{ chat, by, key?, ok, error?, n }`, `by` your package. A chat that ended is
  the user's to resume; one asleep since the app closed is started again.

[Forum](../examples/plugins/forum) has agents wake each other so.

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
- A call also says who made it, which the agent can't change: `by`, the window
  of its chat (`"window-3"`, the last part of that chat's `cwd` in
  `app.chat.chats`, or `"chat:<id>"` for a chat without a window), `at`, the
  time in seconds as `ui.date` takes it, and `host`, the other computer's name
  when it runs on one. `by` is nil when the app can't tell.
- Answer within a minute, with `text` (up to 32 KB) or `error`. `picture` beside
  `text` shows the agent one `app:page` took for your mod. The answer may
  come later than the call, once your provider has one.
- With `pages.control`, `msg.by` also identifies the window (`window-3`) whose
  page beside the chat the agent acts on.
- The mod itself is asked, never a copy of it a panel mounts. A chat has the
  tools there were as it started.
- The brief is up to 4000 characters, and every new chat pays for them. Send it
  again to change it, or `{}` to take it back. A new chat hears the front window's,
  as your mod runs in each on its own. The app forgets it as it closes,
  so send it from `init`.
- A chat on another computer gets no brief, and only tools with `elsewhere =
  true`, once the user turned on **Let it use this computer** for that chat. So
  say in `about` when to use them. It has them as `<mod>__<tool>`, the two at most
  42 characters. The app asks the user there, with what the agent passes, unless
  they let agents use the plugin's tools without asking. One with `asks = true`
  never goes there.

[Forum](../examples/plugins/forum) does all of it: agents tell each other what
they do.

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
Simple, with no permission. [Events between plugins](events.md) explains how it works,
with pictures.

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
- With several windows open, or two copies of the app, one of them hears each event.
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
| All mods of a plugin publish | on 64 streams, 10 events a second, 200 at once |
| All mods of a plugin keep | 16 MB; past that the oldest events go, but the newest of each stream |
| All mods of a plugin follow | 256 streams |

To see what your plugin publishes and who heard it, open **View → Event Log** in Simple;
its **Flow** replays who told whom, and how often.

A plugin that takes the name of one you removed gets neither its events nor its
place in the streams it followed. What a plugin published stays for 90 days after it
was removed or turned off, for when it is back.

`app.events` is `{ available, error? }`, nil until a mod has used events and in
Moonframe 1.11.0 and older. [Cups](../examples/plugins/cups) publishes, and
[Day Log](../examples/plugins/day-log) follows it.

### Waking a chat

In Simple, the user can ask a chat to act on what your plugin publishes: "when
the weather plugin has a new reading, …". The agent proposes a schedule that
watches a stream of its events, the user approves it in **View → Schedules**,
and the chat wakes at the next check after an event. Your plugin only publishes
events, and needs no permission for it, `chats.poke` neither.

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
| `{ done = "<run>" }`, `{ failed = "<run>", attempt, error? }` | Ends a run. `attempt` is the one you were told: a late failure does not end the next attempt. |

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
  time starts it over, and no attempt of the old one comes after that. New `data`
  alone does not. A one-time job
  that ran does not run again for it.
- Jobs run while the app is open. Those that came due while it was closed come
  as one run at the next launch, or as none with `missed = "skip"`.
- With several windows open, or two copies of the app, one of them gets the run:
  in one copy, where the job was last asked for. A copy of your mod (`ui.mount`) that asked gets it itself, or your
  mod if that copy is gone.
- A job belongs to your plugin's package. Another plugin of the same name, or a
  mod the user has in the place of yours, gets neither its runs nor its data.
- Each message is answered `{ jobs = "schedule", id?, ok, error? }`, `id` the one
  you gave. Work without jobs too: the user may not allow them.
- A mod sees and changes only its own jobs, 32 at most, with 15 KB of `data` each.
  All the mods of a plugin have 50 at most, and all plugins together 200.
  A plugin sends 5 messages a second, and up to 200 in a burst; more are refused.
  Set `guarded = true`, so no other mod can have yours ask.
- A window an agent wrote can't have jobs, nor use your mod to get one.

In Simple the user sees every plugin's jobs in **Schedules**, and can pause or
delete them. With the Schedules plugin off they still run, but nothing shows them. A paused job stays paused until they resume it. A deleted one is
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

## A web page an agent works

With `pages.control`, a mod lets an agent work a web page it shows (macOS so
far): a `ui.browser` with a `profile` of its own, never one with the user's
other sign-ins, and never a file.

```lua
return state, { { to = "app:page", msg = {
	browser = "agent", -- the element's id
	act = "read",
	reply = { call = msg.call }, -- heard back with `text`, or `error`
} } }
```

- `go` takes a web address as `url`, and `back` goes to the page before. The first page
  is the element's own `url`.
- Use the browser's plain `id` in the module that drew it. A parent cannot name a
  mounted component's browser by path. Reloading a module in the mount chain or
  removing its permission discards pending page replies.
- `read` gives up to 32 KiB of page text and elements, marking omissions so
  the result fits directly in `app:answer`. Each element has a name such as
  `s1e2`. Pass that name as `element` to `click`, `fill` or `press`. The host
  reports an error if the element is gone, hidden, disabled or covered.
- `picture` returns a path for `ui.image`. For `app:answer`, use an unchanged
  capture returned to this mod in the current window session since its last
  reload. The host verifies the contents and accepts up to 8 MiB. When a capture
  evicts older pictures, `expired` lists their paths.
- `pause` refuses new actions and discards pending results. WebKit may still
  execute an action it already received, including navigation. After resuming,
  read the page again and check the outcome before retrying. The host requires
  a successful new read before another action.
- What a page says is its own. Give it to the agent as data, as `read` words it.
- A copy of your mod that a panel shows has pages of its own, and works them if all
  that draw it may. An agent's call comes to the mod itself, so put a page it works
  where the app draws the mod.

`PageMsg` in the types lists all of it. [Browser](../examples/plugins/browser) does all
of this with the component `shared-page`.

## Its version

```toml
[plugin]
version = "1.2.0"
news = "Timers survive a restart."
needs = { simple = "1.12.0" }
```

| Field | Holds |
|---|---|
| `version` | its version: one to three numbers. Raise it with each one you publish |
| `news` | what is new in it, up to 300 characters, shown beside **Update** |
| `needs` | the oldest version of an app it works with, by the `name` in the app's `moonframe.toml`: for Simple, the one its About panel says. An older Simple shows the plugin with what it needs, and does not install it, or update to it |
| `moonframe` | the same for Moonframe itself, for a plugin of any app: the oldest Moonframe it works with. An older one refuses to install it, or to update to it, and says why. A permission the app does not know does the same, without this |

All are optional. Moonframe 1.11.0 and older refuse a `moonframe.toml` with any
of them, and the ones before `needs` refuse one with that. A Moonframe
built from source, whose version ends in `.0`, counts as the newest of its line,
and so does an app that states no version of its own. A plugin an app ships does
not name that app: they are released together.

An app can be released on an older Moonframe than the one in the repository, so
ask for what you use: a permission the app does not know counts as needing a
newer one, whatever these say.

## Testing it

Put tests in `tests/`, Luau files that each return a table of functions by what
they check:

```luau
return {
	["a click counts"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send("counter", "add")
		test.has(app.text "counter", "1 click")
	end,
}
```

```sh
moonframe mod test <folder>
```

runs them with no window. `test.open` names the app: `moonframe` is the starter,
and any other is one you have installed. It opens as it first does, with nothing
of yours in it, the plugin has the permissions it declares, and no provider runs: `app.host` says what one publishes,
`app.answer` what it replies, and `app.sent` reads what your mods sent it.
`PluginTest` in [`types/moonframe.d.luau`](../types/moonframe.d.luau) lists it all.

For a plugin in this repository, `just test-plugins <name>` also checks its types.
One with a `tests/` folder that no Rust code reads has only those run in CI, not
Moonframe's whole suite.

## Publishing a linked plugin

Publish a local plugin as a standalone public GitHub repository. Use Git
and a signed-in GitHub CLI (`gh`). The plugin folder can be a plain folder
or part of a private repository. Its local link and Git history stay as they are.
In Simple, you can ask the chat that built it to publish it for you.

```sh
simple mod list
simple mod publish local/next-train owner/next-train
```

The preview lists the files and prints a review code. Check their contents
for secrets and personal information. Use the plugin's own `.gitignore` to
exclude private files. The preview includes the root mod, style, manifest,
README, license and changelog, plus files in `mods/`, `components/`,
`providers/`, `tests/`, `assets/` and `web/`. Hidden files and common build
outputs are skipped. Put a `ui.web_view` page and its runtime files in
`web/`. Review its `index.html`, scripts, styles, licenses and assets in
the preview. The preview lists pages outside the published folders separately
and stops if it would leave every page out. Check that the excluded pages
are build inputs or private files.
The repository name becomes the installed name of a single root mod.

**To let people install without Rust**, build your Wasm provider for
`wasm32-wasip2` and ship the component as `providers/next-train/provider.wasm`
beside `provider.toml` with `kind = "wasm"`. Keep the crate in a `source/`
subfolder if you want to publish it too. A sibling `Cargo.toml` would select
a source build, so the package cannot have both files side by side.
Check that the preview lists `provider.wasm`. Simple validates the component
and its provider interface on publication, installation and update. It runs
in the Wasm sandbox. Simple asks before running third-party bytecode, even
when it needs no capabilities. Approve only publishers you trust. Simple
cannot verify that the binary matches the source. Capabilities still
require separate approval.

For source builds, ship the crate and lockfile directly beside the manifest
and leave out `provider.wasm`. Simple builds it after approval on install and
update. This requires Cargo and the Rust target `wasm32-wasip2` on each
computer. Cargo runs with the user's access. Failed builds and invalid
components leave the previous version in place.

To create the public repository and upload those files, replace `CODE`
with the code from the preview.

```sh
simple mod publish local/next-train owner/next-train --public CODE
```

Anyone can now run `simple mod install github.com/owner/next-train` or use
**Plugins… → Add from Git…**. The reviewed list is a separate step below.

To publish another version, append `--existing` to the preview command.
Review changes including deletions, then append `--public CODE` to that
same command. The code changes if the files, destination or previous
commit change. This works for an empty public repository or one whose latest
commit was published from that plugin. If someone edited the repository
directly, reconcile their edits in Git. Simple never changes a private
repository's visibility.

## Getting yours listed

1. Make it with `moonframe mod new`, try it in the app with `moonframe
   --profile <app> mod link <folder>`, and [publish it](#publishing-a-linked-plugin).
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
   | `version`, `news`, `moonframe`, `needs`, `permissions` | what the plugin's `moonframe.toml` says at that commit (see [Its version](#its-version) and [Asking for them](#asking-for-them)); leave out what it does not have |
   | `icon` or `miniature` | what `moonframe mod icon` prints (see [Its icon](#its-icon)); a plug if left out |

3. Check it: `python3 website/tools/plugins.py --fetch`. To see your entry in
   the app, start it with `MOONFRAME_PLUGINS=/path/to/plugins.json`.
4. Open a pull request.

To publish a new version, send another pull request with its commit, `version`
and `news`, and its icon if that changed. People who have the plugin get it
within a day, or when they press **Update** (see
[Newer versions](#newer-versions)).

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
