-- Simple's shell: one chat, and beside it whatever that chat's agent built.
--
-- Each chat's window is the mod `window-<number>` that the
-- agent writes in the user's own `mods` folder (components/simple-chat tells it how). The
-- shell shows it as soon as it is there and puts the chat where the mod's
-- `tab.props` says. The chat is the shell's, not the window's, so a window
-- that breaks never takes away the means to mend it.
--
-- A package may add a sidebar: a mod with `region = "sidebar"`, such as
-- examples/simple-threads. The shell is `guarded`, so that mod can't message
-- it; it asks on the topic `simple/open`, which can only show a chat or an
-- empty new one, and hears what is shown on `simple/chats`.

local chat_export = use "chat-export"
local icon_button = use "icon-button"
local simple_chat = use "simple-chat"
local window_frame = use "window-frame"

-- `n` is its place in this window's list, `window` the number of the window
-- its agent writes: the chat provider gives those out, for every window of
-- the app and every launch.
-- `room` counts the times it was opened with no room for its window.
type Chat = { n: number, window: number, chat: string, title: string?, room: number? }

type State = {
	-- The chat shown; nil for a new one.
	current: number?,
	-- The last `n` given out.
	last: number,
	-- Started chats, newest first.
	chats: { Chat },
	history: boolean,
	query: string,
	-- Only the chat, for a window that is in the way.
	alone: boolean,
	-- A package's sidebar shows, where there is one.
	sidebar: boolean,
	-- The `n` of the last `simple/open` acted on: a topic keeps its last
	-- value, so a reload or the next launch hears it again.
	heard: number,
	-- The window reopens as it was. Not set by a version that didn't.
	reopens: boolean,
}

-- What the app's window grows to as a chat's window first shows.
local ROOM = { width = 1180, height = 760 }
-- How wide a package's sidebar starts.
local SIDEBAR = 240

-- It opens as a launcher, only as high as the field to write in, and grows
-- to a chat once there is more to show.
local LAUNCHER = { width = 680, height = 136 }
local CHAT = { width = 680, height = 480 }

-- Favorites a new chat offers over it; all of them are in Earlier Chats.
local OFFERED = 4

local MENUS: { { title: string, items: { any } } } = {
	{ title = "File", items = {
		{ label = "New Chat", msg = "new", shortcut = "secondary-n" },
		{ label = "New Window", command = "new-window", shortcut = "secondary-shift-n" },
	} },
	{ title = "View", items = {
		{ label = "Earlier Chats", msg = "history", shortcut = "secondary-y" },
		{ label = "Show Only the Chat", msg = "alone", shortcut = "secondary-\\", checked = { alone = true } },
	} },
	{ title = "Window", items = {
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
}

-- What the window `number` is, as its mod's `tab` says, if it is there.
local function window_of(app: any, number: number): any
	local kind = `mod:window-{number}`
	for _, found in app.kinds do
		if found.kind == kind then
			return found
		end
	end
	return nil
end

local function has_window(app: any, number: number): boolean
	return table.find(app.mods, `window-{number}`) ~= nil
end

local function record(app: any, id: string): any
	for _, chat in (app.chat and app.chat.chats) or {} do
		if chat.id == id then
			return chat
		end
	end
	return nil
end

-- A chat's name: its session's, else how it began.
local function title_of(app: any, chat: Chat): string
	local live = record(app, chat.chat)
	local view = live and live.view
	return (view and view.title) or chat.title or "New chat"
end

local function first_line(text: string): string
	local line = string.match(text, "^%s*([^\n]*)") or ""
	local cut = utf8.offset(line, 61)
	return if cut and cut <= #line then string.sub(line, 1, cut - 1) .. "…" else line
end

local function window_number(cwd: string?): number?
	return tonumber(string.match(cwd or "", "window%-(%d+)$") or "")
end

-- Every chat there is: this window's, then those another of the app's
-- windows started, whose own list went with it. Those have no `n` yet.
local function all_chats(state: State, app: any): { any }
	local chats: { any } = table.clone(state.chats)
	local listed = {}
	for _, chat in state.chats do
		listed[chat.chat] = true
	end
	for _, chat in (app.chat and app.chat.chats) or {} do
		local number = window_number(chat.cwd)
		if number and chat.owner == "shell" and not listed[chat.id] then
			table.insert(chats, { window = number, chat = chat.id })
		end
	end
	return chats
end

-- Those the user marked to keep at hand. The chat provider holds the marks, so
-- every window of the app has the same.
local function favorites(chats: { any }, app: any): { any }
	local marked = {}
	for _, chat in (app.chat and app.chat.chats) or {} do
		marked[chat.id] = chat.favorite == true
	end
	local kept: { any } = {}
	for _, chat in chats do
		if marked[chat.chat] then
			table.insert(kept, chat)
		end
	end
	return kept
end

-- Whether the app's window has no room for a chat's window beside the chat.
local function cramped(app: any): boolean
	return (app.window.width or ROOM.width) <= CHAT.width
end

local function star(id: string, on: boolean): Element
	return icon_button {
		icon = "star",
		size = "small",
		tooltip = if on then "Remove from favorites" else "Add to favorites",
		active = on,
		msg = { favorite = id, on = not on },
	}
end

-- What the chat's agent can do for the user besides its own window (the
-- brief in components/simple-chat says how). How much an agent may do
-- unasked, and the answers to its questions, are not here: those stay the
-- user's.
local COMMANDS: { AgentCommand } = {
	{ name = "new_chat", about = "Show a new, empty chat. This one goes on in the list.", msg = "new" },
	{ name = "show_chat", about = "Show another chat.", msg = "show-chat", value = "a chat's `id` in `chats`" },
	{ name = "show_chats", about = "Show the list of earlier chats.", msg = "show-chats" },
	{ name = "hide_window", about = "Show only the chat, without its window.", msg = "hide-window" },
	{ name = "show_window", about = "Show the chat's window beside it again.", msg = "show-window" },
	{ name = "make_room", about = "Make the app's window larger, if it is smaller than a chat's window needs.", msg = "make-room" },
	{ name = "share_chat", about = "Open the panel where the user shares or saves the chat shown, with all in it.", msg = "share-chat" },
	{ name = "delete_chat", about = "End a chat and take it off the list, for good.", msg = "delete-chat", value = "a chat's `id` in `chats`", asks = true },
	{ name = "add_favorite", about = "Mark a chat as a favorite, offered with each new chat and never dropped for being old.", msg = "add-favorite", value = "a chat's `id` in `chats`" },
	{ name = "remove_favorite", about = "Make a chat no longer a favorite.", msg = "remove-favorite", value = "a chat's `id` in `chats`" },
	{ name = "set_model", about = "Change the model a chat runs on.", msg = "set-model", value = "a chat's `id`, a space, and a choice's `id` in `model.choices`", asks = true },
	{ name = "set_effort", about = "Change how hard a chat's model thinks.", msg = "set-effort", value = "a chat's `id`, a space, and a choice's `id` in `effort.choices`", asks = true },
}

-- What an agent is told of the app as it shows.
local function tells(state: State, app: any): any
	local chats: { any } = {}
	for _, chat in all_chats(state, app) do
		local shown = window_of(app, chat.window)
		local live = record(app, chat.chat)
		table.insert(chats, {
			id = `{chat.window}:{chat.chat}`,
			title = title_of(app, chat),
			window = `window-{chat.window}`,
			kind = shown and shown.title,
			shown = chat.n ~= nil and chat.n == state.current,
			favorite = live ~= nil and live.favorite == true,
		})
	end
	local told: { [string]: any } = { chats = chats, list_open = state.history, window_hidden = state.alone }
	for _, chat in state.chats do
		if chat.n == state.current then
			local live = record(app, chat.chat)
			for _, name in { "model", "effort" } do
				local control = live and live.view and live.view[name]
				if control then
					local choices: { any } = {}
					for _, choice in control.choices or {} do
						table.insert(choices, { id = choice.id, name = choice.name })
					end
					told[name] = { current = control.current, choices = choices }
				end
			end
		end
	end
	return told
end

-- What the user is asked before an agent does one of those that ask.
local function question(state: State, app: any, command: string, value: string?): string?
	local id, choice = string.match(value or "", "^(%S+)%s*(.*)$")
	for _, chat in all_chats(state, app) do
		if `{chat.window}:{chat.chat}` == id then
			local title = title_of(app, chat)
			if command == "delete_chat" then
				return `Delete the chat “{title}”?`
			elseif command == "set_model" then
				return `Switch the chat “{title}” to the model “{choice}”?`
			elseif command == "set_effort" then
				return `Set how hard the model of “{title}” thinks to “{choice}”?`
			end
		end
	end
	return nil
end

local function past(state: State, app: any): Element
	local rows: { any } = {}
	local query = string.lower(state.query)
	local chats = all_chats(state, app)
	-- The favorites first.
	local listed = favorites(chats, app)
	local marked = #listed
	for _, chat in chats do
		if not table.find(listed, chat) then
			table.insert(listed, chat)
		end
	end
	for index, chat in listed do
		local title = title_of(app, chat)
		local shown = window_of(app, chat.window)
		local kind = if shown then shown.title else "Chat"
		if query == "" or string.find(string.lower(`{title} {kind}`), query, 1, true) then
			local live = record(app, chat.chat)
			local working = live and live.status == "live" and live.view and live.view.status == "working"
			table.insert(rows, ui.row {
				key = `past-{chat.chat}`,
				class = "past-row",
				height = 40,
				shrink = false,
				align = "center",
				selected = chat.n ~= nil and chat.n == state.current,
				msg = { open = chat, cramped = cramped(app) },
				ui.row {
					width = 22,
					justify = "center",
					ui.icon { name = if shown and shown.icon then shown.icon else "message-square", tone = if shown then "accent" else "muted" },
				},
				ui.text { title, truncate = true },
				ui.spacer(),
				working and ui.icon { name = "loader-circle", size = "small", spin = true },
				ui.text { kind, size = "small", tone = "muted" },
				star(chat.chat, index <= marked),
				icon_button { icon = "trash-2", size = "small", tooltip = "Delete this chat", msg = { forget = chat.chat } },
			})
		end
	end
	return ui.column {
		grow = true,
		gap = "none",
		ui.column {
			grow = true,
			scroll = true,
			gap = "none",
			style = { padding = { 6, 10 } },
			#rows == 0 and ui.row {
				justify = "center",
				style = { padding = { 40, 0 } },
				ui.text { if query == "" then "No chats yet" else "No chat matches", tone = "muted" },
			},
			table.unpack(rows),
		},
		ui.row {
			shrink = false,
			style = { padding = { 8, 16, 16, 16 } },
			ui.input { id = "past", class = "past-search", grow = true, focus = true, value = state.query, placeholder = "Search chats", change = "query", keys = { escape = "history" } },
		},
	}
end

-- The favorites over a new chat, one click away.
local function offered(chats: { any }, app: any): Element?
	local kept = favorites(chats, app)
	if #kept == 0 then
		return nil
	end
	local pills: { any } = {}
	for index = 1, math.min(#kept, OFFERED) do
		local chat = kept[index]
		local shown = window_of(app, chat.window)
		local title = title_of(app, chat)
		table.insert(pills, ui.row {
			key = `favorite-{chat.chat}`,
			class = "favorite",
			max_width = 130,
			align = "center",
			gap = "small",
			tooltip = title,
			msg = { open = chat, cramped = cramped(app) },
			ui.icon { name = if shown and shown.icon then shown.icon else "star", size = "small", tone = "accent" },
			ui.text { title, size = "small", truncate = true },
		})
	end
	if #kept > OFFERED then
		table.insert(pills, icon_button { icon = "ellipsis", size = "small", tooltip = "All favorites (⌘Y)", msg = "history" })
	end
	return ui.row { class = "favorites", align = "center", gap = "small", table.unpack(pills) }
end

-- The chat `n`, and its window `number` where its `place` puts it. The chat is
-- always the same pane of the same splits, with room for the window on each
-- side of it, so the window slides in and the chat only moves over.
local function beside_chat(app: any, n: number, room: number, number: number?, talk: any, there: boolean, shown: boolean, place: any, sidebar: number): any
	local side = place.chat or "right"
	local width = math.clamp(tonumber(place.width) or 360, 280, 640)
	local height = math.clamp(tonumber(place.height) or 260, 160, 600)
	-- Its own id, so each chat's window asks for room once, and again each time
	-- its chat is opened without it.
	local content = there and window_frame { id = `w{n}-{room}`, mod = `window-{number}`, width = ROOM.width + sidebar, height = ROOM.height, small = place.small == true }
	if side == "float" and shown then
		return ui.column {
			grow = true,
			gap = "none",
			content,
			ui.column { class = "floating-chat", width = width, height = height + 140, float = { at = "bottom-right", inset = 16 }, talk },
		}
	end
	-- How far it slides: what the chat leaves once the app's window has grown.
	local wide = (app.window.width or ROOM.width + sidebar) - sidebar
	local high = (app.window.height or ROOM.height) - 40
	if not place.small then
		wide = math.max(wide, ROOM.width)
		high = math.max(high, ROOM.height - 40)
	end
	local function window_pane(at: string, size: number): any
		return ui.pane {
			class = "window-pane",
			size = math.max(size, 160),
			min = 160,
			gap = "none",
			visible = shown and side == at,
			lazy = true,
			side == at and content,
		}
	end
	local across = shown and side ~= "bottom"
	return ui.vsplit {
		id = `rows-{n}`,
		window_pane("bottom", high - height),
		ui.pane {
			size = if shown and side == "bottom" then height else nil,
			-- A launcher has less than a chat needs.
			min = math.clamp((app.window.height or CHAT.height) - 40, 60, 140),
			fixed = shown and side == "bottom",
			gap = "none",
			ui.hsplit {
				id = `split-{n}`,
				window_pane("right", wide - width),
				ui.pane { size = if across then width else nil, reset = width, min = 280, fixed = across, talk },
				window_pane("left", wide - width),
			},
		},
	}
end

-- The chat shown, if it has started.
local function current(state: State): Chat?
	for _, chat in state.chats do
		if chat.n == state.current then
			return chat
		end
	end
	return nil
end

-- Shows a chat, taking one that another window of the app started into this
-- one's list, and asks for all of it: its view may be one already there, which
-- another chat was in, and that asks only as it starts. `tight` says there is
-- no room for its window.
local function open(state: State, chat: any, tight: boolean?): { any }
	for _, kept in state.chats do
		if kept.chat == chat.chat then
			chat = kept
		end
	end
	if not chat.n then
		state.last += 1
		chat = { n = state.last, window = chat.window, chat = chat.chat }
		table.insert(state.chats, chat)
	end
	if tight then
		chat.room = (chat.room or 0) + 1
	end
	state.current = chat.n
	state.history = false
	return { { to = "provider:chat", msg = { focus = chat.chat } }, { to = "app:grow", msg = CHAT } }
end

-- Takes a chat off the list, and ends it.
local function forget(state: State, id: string): (State, { any })
	for index, chat in state.chats do
		if chat.chat == id then
			table.remove(state.chats, index)
			if state.current == chat.n then
				state.current = nil
			end
			break
		end
	end
	return state, { { to = "provider:chat", msg = { close = id } } }
end

-- One of `COMMANDS` with a value, as an agent ran it.
local function run(state: State, command: string, value: string): (State, { any }?)
	local number, id, choice = string.match(value, "^(%d+):(%S+)%s*(.*)$")
	if not number or not id then
		return state, nil
	end
	if command == "show-chat" then
		return state, open(state, { window = tonumber(number), chat = id })
	elseif command == "delete-chat" then
		return forget(state, id)
	elseif command == "add-favorite" or command == "remove-favorite" then
		return state, { { to = "provider:chat", msg = { favorite = id, on = command == "add-favorite" } } }
	elseif command == "set-model" or command == "set-effort" then
		return state, { { to = "provider:chat", msg = { chat = id, setting = string.sub(command, 5), value = choice } } }
	end
	return state, nil
end

-- What a sidebar asks for: `{ n, new = true }` or `{ n, chat, window }`.
local function asked(state: State, ask: any): { any }?
	if type(ask) ~= "table" or type(ask.n) ~= "number" or ask.n == state.heard then
		return nil
	end
	state.heard = ask.n
	if ask.new then
		state.current = nil
		state.history = false
	elseif type(ask.chat) == "string" and type(ask.window) == "number" then
		return open(state, { window = ask.window, chat = ask.chat })
	end
	return nil
end

-- What a sidebar needs to know of the shell: the chat shown, how each of
-- this window's began, and the `n` to count its next ask from.
local function shared(state: State): any
	local titles = {}
	local showing = nil
	for _, chat in state.chats do
		titles[chat.chat] = chat.title
		if chat.n == state.current then
			showing = chat.chat
		end
	end
	return { to = "topic:simple/chats", msg = { current = showing, titles = titles, heard = state.heard } }
end

local function step(state: State, msg: any): (State?, { any }?)
	if msg == "new" then
		state.current = nil
		state.history = false
	elseif msg == "history" then
		state.history = not state.history
		state.query = ""
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg == "room" then
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg == "alone" then
		state.alone = not state.alone
	elseif msg == "show-chats" then
		state.history = true
		state.query = ""
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg == "hide-window" or msg == "show-window" then
		state.alone = msg == "hide-window"
		state.history = false
	elseif msg == "make-room" then
		return state, { { to = "app:grow", msg = ROOM } }
	elseif msg == "share-chat" then
		local shown = current(state)
		if shown then
			state.history = false
			return state, { { to = `chat-export#export-{shown.n}`, msg = "open" } }
		end
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif type(msg.msg) == "string" and string.match(msg.msg, "^%l+%-%l+$") then
		return run(state, msg.msg, msg.value or "")
	elseif msg.topic == "simple/open" then
		return state, asked(state, msg.value)
	elseif msg.sidebar ~= nil then
		state.sidebar = msg.sidebar == true
		if state.sidebar then
			return state, { { to = "app:grow", msg = { width = CHAT.width + SIDEBAR, height = CHAT.height } } }
		end
	elseif msg.msg == "query" then
		state.query = msg.value or ""
	elseif msg.open then
		-- The user's click also starts its agent again, if that ended while the
		-- app was closed. A package or an agent only gets the chat shown.
		local sends = open(state, msg.open, msg.cramped)
		table.insert(sends, { to = "provider:chat", msg = { focus = msg.open.chat, wake = true } })
		return state, sends
	elseif msg.favorite then
		return state, { { to = "provider:chat", msg = { favorite = msg.favorite, on = msg.on == true } } }
	elseif msg.started then
		-- The first prompt of the chat of that number started its session.
		local number = window_number(msg.cwd)
		if number then
			state.current = msg.started
			state.last = math.max(state.last, msg.started)
			table.insert(state.chats, 1, { n = msg.started, window = number, chat = msg.chat, title = first_line(msg.prompt or "") })
		end
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg.msg == "link" then
		if string.match(msg.url or "", "^https?://") then
			return state, { { to = "app:open", msg = msg.url } }
		end
	elseif msg.forget then
		return forget(state, msg.forget)
	end
	return nil, nil
end

return mod<<State>> {
	-- It may start agents (providers/chat), and the windows they write may
	-- not: those can't message it or its chat.
	guarded = true,

	agents = { commands = COMMANDS, tells = tells, question = question },

	window = { titlebar = "hidden", traffic_lights = { x = 14, y = 14 }, size = { width = LAUNCHER.width, height = LAUNCHER.height }, min_size = { width = 640, height = LAUNCHER.height }, remember = "first" },

	about = {
		version = "0.1",
		description = "A small chat whose agent builds the window you need.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = MENUS,

	init = function(previous: any, _: any, restored: boolean)
		local state = previous or {}
		state.last = state.last or 0
		if restored and not state.reopens then
			-- Left by a version that opened each launch on a new chat, in the
			-- launcher: no size was kept, so it does once more.
			state.current = nil
			state.last += 1
			state.history = false
		end
		state.reopens = true
		state.chats = state.chats or {}
		for _, chat in state.chats do
			chat.window = chat.window or chat.n
		end
		state.query = state.query or ""
		state.history = state.history == true
		state.alone = state.alone == true
		state.sidebar = state.sidebar ~= false
		state.heard = state.heard or 0
		local sends: { any } = { shared(state) }
		local left = restored and current(state)
		if left then
			table.insert(sends, { to = "provider:chat", msg = { focus = left.chat, wake = true } })
		end
		return state, sends
	end,

	subscribe = { "simple/open" },

	update = function(state, msg)
		local _, sends = step(state, msg)
		local out = sends or {}
		table.insert(out, shared(state))
		return state, out
	end,

	view = function(state, app)
		local n = state.current or state.last + 1
		local chat: Chat? = nil
		for _, kept in state.chats do
			if kept.n == n then
				chat = kept
			end
		end
		local there = chat ~= nil and has_window(app, chat.window)
		local beside = there and not state.alone and not state.history
		local shown = chat and window_of(app, chat.window)
		local place = (shown and shown.props) or {}
		-- Only a package adds one; without it nothing of it shows.
		local regions: any = app.regions or {}
		local has_sidebar = #(regions.sidebar or {}) > 0
		-- A launcher has no room for it; its button makes some.
		local launcher = chat == nil and (app.window.height or CHAT.height) < 300
		local sidebar = has_sidebar and state.sidebar and not launcher
		local mac = app.window.platform == "macos" and not app.window.fullscreen
		local title = if state.history then "Earlier chats" elseif chat then title_of(app, chat) else nil

		local talk = simple_chat { app = app, launcher = launcher, room = "room", seat = n, window = chat and chat.window, locates = app.location ~= nil and app.location.available == true, chat = chat and chat.chat, started = { started = n }, link = "link" }
		local body: any
		if state.history then
			body = past(state, app)
		else
			body = beside_chat(app, n, (chat and chat.room) or 0, chat and chat.window, talk, there, beside, place, if sidebar then SIDEBAR else 0)
		end
		local pinned = chat and record(app, chat.chat)
		local lights = ui.row { width = if mac then 76 else 0, shrink = false }
		local toggle = has_sidebar and icon_button { icon = "panel-left", size = "small", tooltip = if sidebar then "Hide the sidebar" else "Show the sidebar", msg = { sidebar = not sidebar } }
		local main = ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "simple-bar",
				state = if beside then "joined" else nil,
				drag = true,
				height = 40,
				shrink = false,
				align = "center",
				not sidebar and lights,
				not sidebar and toggle,
				not chat and not state.history and offered(all_chats(state, app), app),
				ui.spacer(),
				title and ui.text { title, size = "small", tone = "muted", truncate = true },
				ui.spacer(),
				there and state.alone and icon_button { icon = "app-window", size = "small", tooltip = "Show the window again (⌘\\)", msg = "alone" },
				pinned and not state.history and star(pinned.id, pinned.favorite == true),
				-- Drawn in Earlier Chats too, to hear an agent open it from there.
				chat and chat_export { id = `export-{chat.n}`, hidden = state.history, chat = chat.chat, title = title_of(app, chat), mac = app.window.platform == "macos" },
				icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = state.history, msg = "history" },
				icon_button { icon = "square-pen", size = "small", tooltip = "New chat (⌘N)", msg = "new" },
			},
			body,
		}
		if not has_sidebar then
			return main
		end
		return ui.hsplit {
			id = "sidebar",
			ui.pane {
				class = "simple-sidebar",
				size = SIDEBAR,
				reset = SIDEBAR,
				min = 180,
				max = 360,
				fixed = true,
				visible = sidebar,
				lazy = true,
				gap = "none",
				ui.row { class = "simple-bar", drag = true, height = 40, shrink = false, align = "center", lights, ui.spacer(), toggle },
				ui.region { name = "sidebar" },
			},
			ui.pane { min = 280, gap = "none", main },
		}
	end,
}
