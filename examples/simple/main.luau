-- Simple's shell: one chat, and beside it whatever that chat's agent built.
--
-- Each chat's window is the mod `window-<number>` that the
-- agent writes in the user's own `mods` folder (components/simple-chat tells it how). The
-- shell shows it as soon as it is there and puts the chat where the mod's
-- `tab.props` says. The chat is the shell's, not the window's, so a window
-- that breaks never takes away the means to mend it.
--
-- A package may add a mod to three places, by its `region`: a `sidebar`, such
-- as examples/simple-threads, a tab of the panel on the `right`, where the
-- chat's agent can open some too (components/side-panel), and the `status`
-- line under the chat, or its right end, `status-right`. The last three are named
-- as the starter app's, so one plugin fits both. The shell is `guarded`, so
-- those mods can't message it; they ask on the topic `simple/open`, which can
-- only show a chat or an empty new one, and hear what is shown on
-- `simple/chats`. One the user allowed may put words in the message box, with
-- `app:suggest`, which the app tells the shell of; only the user sends them.

local chat_export = use "chat-export"
local favorite_chats = use "favorite-chats"
local icon_button = use "icon-button"
local make_room = use "make-room"
local mcp_servers = use "mcp-servers"
local room_check = use "room-check"
local side_panel = use "side-panel"
local simple_accounts = use "simple-accounts"
local simple_chat = use "simple-chat"
local simple_ideas = use "simple-ideas"
local window_frame = use "window-frame"
local window_places = use "window-places"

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
	-- The panel on the right shows, where there is room for it: until the
	-- user says, when it has a tab.
	panel: boolean?,
	-- How often an agent asked for room, each once acted on by its size.
	room: number?,
	-- The window has grown past the launcher, so closing Earlier Chats
	-- leaves it as it is rather than giving the room back.
	roomy: boolean,
	-- The Accounts panel shows.
	accounts: boolean?,
	-- The Tools panel is open, so closing Earlier Chats keeps the room it
	-- needs (components/mcp-servers).
	tools: boolean,
	-- The `n` of the last `simple/open` acted on: a topic keeps its last
	-- value, so a reload or the next launch hears it again.
	heard: number,
	-- The window reopens as it was. Not set by a version that didn't.
	reopens: boolean,
	-- Why the chat provider would not mark one more favorite, until the user
	-- does something else.
	refused: string?,
	-- What a new chat offers to start from, as the agent last suggested
	-- (components/simple-ideas); kept for the next launch.
	ideas: { any }?,
	-- Where each chat's views show, by chat and view: components/window-places
	-- says.
	placed: { [string]: { views: { any }, panes: { any }, out: { [string]: boolean } } },
	-- What a package last suggested sending, for the chat shown then.
	suggested: { n: number, seat: number, text: string, by: string }?,
}

-- What the app's window grows to as a chat's window first shows.
local ROOM = { width = 1180, height = 760 }
-- How wide a package's sidebar starts.
local SIDEBAR = 240
-- How wide the panel on the right starts, and the least it leaves the chat, and
-- the chat with a window beside it.
local PANEL = 320
local BESIDE_PANEL, BOTH_BESIDE_PANEL = 360, 640
-- How high the packages' status line is.
local STATUS = 28

-- It opens as a launcher, only as high as the field to write in, and grows
-- to a chat once there is more to show. Over the field, a row of ideas.
local LAUNCHER = { width = 680, height = 184 }
local CHAT = { width = 680, height = 480 }

-- What says where a chat's views show.
local PLACES = "window-places#places"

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

-- The chat provider's records by `id`, for what goes through every chat.
local function records(app: any): { [string]: any }
	local by_id = {}
	for _, chat in (app.chat and app.chat.chats) or {} do
		by_id[chat.id] = chat
	end
	return by_id
end

-- The prompts a chat's agent is at or has waiting.
local function prompts(view: any): { string }
	local out: { string } = {}
	for _, queued in (view and view.queue) or {} do
		table.insert(out, queued.text)
	end
	local rows = (view and view.status == "working" and view.rows) or {}
	for index = #rows, 1, -1 do
		if rows[index].type == "user" then
			table.insert(out, rows[index].text)
			break
		end
	end
	return out
end

-- A chat's name: its session's, as in its record `live`, else how it began.
local function title_of(live: any, chat: Chat): string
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

-- Those the user marked to keep at hand, then the others, each in the order
-- of `chats`. The chat provider holds the marks, so every window of the app has
-- the same.
local function by_favorite(chats: { any }, live: { [string]: any }): ({ any }, { any })
	local kept: { any }, others: { any } = {}, {}
	for _, chat in chats do
		local found = live[chat.chat]
		table.insert(if found and found.favorite == true then kept else others, chat)
	end
	return kept, others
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
	{ name = "open_in_window", about = "Move one of this chat's views out to a window of its own, as it is, or raise that window.", msg = "place-window", value = "a view's `id` in `views`" },
	{ name = "put_beside", about = "Put a view that is in a window of its own, or hidden, back beside the chat.", msg = "place-beside", value = "a view's `id` in `views`" },
	{ name = "make_room", about = "Make the app's window larger, if it is smaller than a chat's window needs.", msg = "make-room" },
	{ name = "show_accounts", about = "Open the panel where the user signs in to services, such as their mail, and sees which chats may use them.", msg = "show-accounts" },
	{ name = "export_debug", about = "Open the panel where the user exports the chat shown for debugging: a zip with all in it, to find what went wrong. Simple cannot open it again.", msg = "export-debug" },
	{ name = "delete_chat", about = "End a chat and take it off the list, for good.", msg = "delete-chat", value = "a chat's `id` in `chats`", asks = true },
	{ name = "add_favorite", about = "Mark a chat as a favorite, offered with each new chat and never dropped for being old.", msg = "add-favorite", value = "a chat's `id` in `chats`" },
	{ name = "remove_favorite", about = "Make a chat no longer a favorite.", msg = "remove-favorite", value = "a chat's `id` in `chats`" },
	{ name = "set_model", about = "Change the model a chat runs on.", msg = "set-model", value = "a chat's `id`, a space, and a choice's `id` in `model.choices`", asks = true },
	{ name = "set_effort", about = "Change how hard a chat's model thinks.", msg = "set-effort", value = "a chat's `id`, a space, and a choice's `id` in `effort.choices`", asks = true },
	{ name = "show_tools", about = "Open the panel of the user's MCP servers, to add one, sign in or turn one off.", msg = "show-tools" },
	{ name = "add_mcp_server", about = "Add an MCP server that every chat gets from now on (chats started before may need starting again). Never one the user did not ask for.", msg = "add-mcp", value = "a preset's `id` in `mcp.presets`, or the server's https URL", asks = true },
}

-- Each chat's title by its window's mod: who asks for an account. The shell
-- draws as a chat streams, so it is one pass, and none unless they show: in
-- a question, or in the open panel.
local function parties(state: State, app: any): { [string]: string }
	local titles: { [string]: string } = {}
	local accounts = app.accounts
	if #accounts.asks == 0 and not (state.accounts and #accounts.grants + #accounts.denied > 0) then
		return titles
	end
	for _, chat in state.chats do
		titles[`window-{chat.window}`] = chat.title or "New chat"
	end
	for _, chat in (app.chat and app.chat.chats) or {} do
		local number = window_number(chat.cwd)
		if number and chat.owner == "shell" then
			local party = `window-{number}`
			titles[party] = (chat.view and chat.view.title) or titles[party] or "New chat"
		end
	end
	return titles
end

-- Takes back what the window of that number may use: its chat is gone, or
-- a new one has its number.
local function revoke(number: number): any
	return { to = "provider:accounts", msg = { revoke = `window-{number}` } }
end

-- What an agent is told of the app as it shows.
local function tells(state: State, app: any): any
	local chats: { any } = {}
	local by_id = records(app)
	for _, chat in all_chats(state, app) do
		local shown = window_of(app, chat.window)
		local live = by_id[chat.chat]
		table.insert(chats, {
			id = `{chat.window}:{chat.chat}`,
			title = title_of(live, chat),
			window = `window-{chat.window}`,
			kind = shown and shown.title,
			shown = chat.n ~= nil and chat.n == state.current,
			favorite = live ~= nil and live.favorite == true,
		})
	end
	local told: { [string]: any } = { chats = chats, list_open = state.history, window_hidden = state.alone }
	if app.mcp and app.mcp.available then
		local servers: { any } = {}
		for _, server in app.mcp.servers or {} do
			table.insert(servers, { name = server.name, state = server.state, tools = server.tools })
		end
		local presets: { any } = {}
		for _, preset in app.mcp.presets or {} do
			if not preset.added then
				table.insert(presets, { id = preset.id, name = preset.name })
			end
		end
		told.mcp = { servers = servers, presets = presets }
	end
	for _, chat in state.chats do
		if chat.n == state.current then
			local placed = state.placed[chat.chat]
			told.views = if placed then placed.views else {}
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
	if command == "add_mcp_server" then
		local target = value or ""
		for _, preset in (app.mcp and app.mcp.presets) or {} do
			if preset.id == target then
				target = `{preset.name} ({preset.target})`
			end
		end
		return `Add the MCP server {target} for every chat, here and in Sheprd?`
	end
	local id, choice = string.match(value or "", "^(%S+)%s*(.*)$")
	for _, chat in all_chats(state, app) do
		if `{chat.window}:{chat.chat}` == id then
			local title = title_of(record(app, chat.chat), chat)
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
	local by_id = records(app)
	local windows = {}
	for _, kind in app.kinds do
		windows[kind.kind] = kind
	end
	-- The favorites first.
	local listed, others = by_favorite(all_chats(state, app), by_id)
	local marked = #listed
	table.move(others, 1, #others, marked + 1, listed)
	for index, chat in listed do
		local live = by_id[chat.chat]
		local title = title_of(live, chat)
		local shown = windows[`mod:window-{chat.window}`]
		local kind = if shown then shown.title else "Chat"
		-- The opening of the agent's last answer, kept by an ended chat too.
		local reply = live and live.view and live.view.reply
		if query == "" or string.find(string.lower(`{title} {kind} {reply or ""}`), query, 1, true) then
			local working = live and live.status == "live" and live.view and live.view.status == "working"
			table.insert(rows, ui.row {
				key = `past-{chat.chat}`,
				class = "past-row",
				shrink = false,
				align = "start",
				selected = chat.n ~= nil and chat.n == state.current,
				msg = { open = chat },
				ui.row {
					width = 22,
					height = 24,
					shrink = false,
					justify = "center",
					align = "center",
					ui.icon { name = if shown and shown.icon then shown.icon else "message-square", tone = if shown then "accent" else "muted" },
				},
				ui.column {
					grow = true,
					gap = "none",
					ui.row {
						height = 24,
						align = "center",
						ui.text { title, truncate = true },
						ui.spacer(),
						working and ui.icon { name = "loader-circle", size = "small", spin = true },
						ui.text { kind, size = "small", tone = "muted" },
						star(chat.chat, index <= marked),
						icon_button { icon = "trash-2", size = "small", tooltip = "Delete this chat", msg = { forget = chat.chat, window = chat.window } },
					},
					reply and ui.text { reply, class = "past-reply", size = "small", tone = "muted", lines = 2 },
				},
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

-- The favorites over a new chat (components/favorite-chats).
local function offered(chats: { any }, app: any): Element?
	local by_id = records(app)
	local kept: { any } = {}
	for _, chat in (by_favorite(chats, by_id)) do
		local shown = window_of(app, chat.window)
		table.insert(kept, { title = title_of(by_id[chat.chat], chat), icon = shown and shown.icon, chat = chat })
	end
	return if #kept > 0 then favorite_chats { chats = kept } else nil
end

-- The chat `n`, and its window `number` where its `place` puts it. The chat is
-- always the same pane of the same splits, with room for the window on each
-- side of it, so the window slides in and the chat only moves over. What
-- packages show around them is `taken` from the app's window; `wanted` is the
-- width of it all, once there is room. `there` is what shows of the window: its
-- own view (`main`) and its `panes`.
local function beside_chat(app: any, n: number, room: number, number: number?, talk: any, there: any, shown: boolean, place: any, taken: { width: number, height: number, wanted: number }): any
	local side = place.chat or "right"
	local width = math.clamp(tonumber(place.width) or 360, 280, 640)
	local height = math.clamp(tonumber(place.height) or 260, 160, 600)
	-- Its own id, so each chat's window asks for room once, and again each time
	-- its chat is opened without it.
	local content = there and window_frame { id = `w{n}-{room}`, mod = `window-{number}`, width = ROOM.width + taken.wanted, height = ROOM.height + taken.height, small = place.small == true, main = there.main, panes = there.panes }
	if side == "float" and shown then
		return ui.column {
			grow = true,
			gap = "none",
			content,
			ui.column { class = "floating-chat", width = width, height = height + 140, float = { at = "bottom-right", inset = 16 }, talk },
		}
	end
	-- How far it slides: what the chat leaves once the app's window has grown.
	local wide = (app.window.width or ROOM.width + taken.width) - taken.width
	local high = (app.window.height or ROOM.height + taken.height) - 40 - taken.height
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
			min = math.clamp((app.window.height or CHAT.height) - 40 - taken.height, 60, 140),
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

-- The launcher gives back the room Earlier Chats or Tools grew it by, once
-- neither shows, unless the user resized it since (`app:grow` keeps that).
local function give_back(state: State): { any }?
	if state.history or state.tools or state.roomy or state.current ~= nil then
		return nil
	end
	return { { to = "app:grow", msg = "back" } }
end

-- Leaves Earlier Chats.
local function close_history(state: State): { any }?
	if not state.history then
		return nil
	end
	state.history = false
	return give_back(state)
end

-- Shows a chat, taking one that another window of the app started into this
-- one's list, and asks for all of it: its view may be one already there, which
-- another chat was in, and that asks only as it starts. `room_check` answers
-- where there is no room for its window.
local function open(state: State, chat: any): { any }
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
	state.current = chat.n
	state.history = false
	-- It shows in the room Earlier Chats made, or makes some.
	state.roomy = true
	return {
		{ to = "provider:chat", msg = { focus = chat.chat } },
		{ to = "app:grow", msg = CHAT },
		{ to = "room-check#room", msg = "open" },
	}
end

-- Takes a chat off the list, and ends it.
local function forget(state: State, id: string, window: number?): (State, { any })
	for index, chat in state.chats do
		if chat.chat == id then
			table.remove(state.chats, index)
			if state.current == chat.n then
				state.current = nil
			end
			break
		end
	end
	local sends: { any } = { { to = "provider:chat", msg = { close = id } }, { to = PLACES, msg = { forget = id } } }
	if window then
		table.insert(sends, revoke(window))
	end
	return state, sends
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
		return forget(state, id, tonumber(number))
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

-- Asks for all of a chat the user opened, and for its agent to start again if
-- that ended while the app was closed.
local function waking(id: string): any
	return { to = "provider:chat", msg = { focus = id, wake = true } }
end

local function step(state: State, msg: any): (State?, { any }?)
	state.refused = nil
	if msg == "new" then
		state.current = nil
		return state, close_history(state)
	elseif msg == "history" then
		state.query = ""
		if state.history then
			local back = close_history(state)
			local chat = current(state)
			-- Its agent was left asleep, if the app reopened on the list.
			return state, if chat then { waking(chat.chat) } else back
		end
		state.history = true
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg == "room" then
		state.roomy = true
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
	elseif msg == "accounts-open" or msg == "accounts-closed" then
		state.accounts = msg == "accounts-open"
	elseif msg == "show-accounts" then
		return state, { { to = "simple-accounts#accounts", msg = "open" } }
	elseif msg == "tools-open" then
		state.tools = true
	elseif msg == "tools-closed" then
		state.tools = false
		return state, give_back(state)
	elseif msg == "show-tools" then
		state.history = false
		return state, { { to = "mcp-servers#tools", msg = "open" } }
	elseif msg == "make-room" then
		state.roomy = true
		-- The view knows how much what packages show takes.
		state.room = (state.room or 0) + 1
		return state, nil
	elseif msg == "export-debug" then
		local shown = current(state)
		if shown then
			state.history = false
			return state, { { to = `chat-export#export-{shown.n}`, msg = "open" } }
		end
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.msg == "add-mcp" then
		local value = msg.value or ""
		local add = if string.match(value, "^https://") then { url = value } else value
		return state, { { to = "provider:mcp", msg = { add = add, id = "agent-add" } } }
	elseif msg.reply == "agent-add" then
		-- The agent heard `Done.` as it asked: a change that failed shows in
		-- the panel, where the user can see why and try again.
		if not msg.ok then
			return state, { { to = "mcp-servers#tools", msg = { problem = msg.error or "The server could not be added." } } }
		end
	elseif msg.placed then
		state.placed = msg.placed
	elseif msg.place then
		return state, { { to = PLACES, msg = msg } }
	elseif msg.msg == "place-window" or msg.msg == "place-beside" then
		return state, { { to = PLACES, msg = { place = msg.value, at = string.sub(msg.msg, 7), quiet = true } } }
	elseif type(msg.msg) == "string" and string.match(msg.msg, "^%l+%-%l+$") then
		return run(state, msg.msg, msg.value or "")
	elseif msg.ask then
		-- A question about an account, from the `accounts` provider, with what
		-- a change would send.
		state.roomy = true
		return state, { { to = "simple-accounts#accounts", msg = msg } }
	elseif msg.ideas then
		state.ideas = msg.ideas
	elseif msg.topic == "simple/open" then
		return state, asked(state, msg.value)
	elseif msg.topic == "app/suggested" then
		local last = state.suggested
		state.suggested = { n = (if last then last.n else 0) + 1, seat = state.current or state.last + 1, text = msg.value.text, by = msg.value.by }
		return state, close_history(state)
	elseif msg.sidebar ~= nil then
		state.sidebar = msg.sidebar == true
		if state.sidebar then
			state.roomy = true
			return state, { { to = "app:grow", msg = { width = CHAT.width + SIDEBAR, height = CHAT.height } } }
		end
	elseif msg.panel ~= nil then
		state.panel = msg.panel == true
		if state.panel then
			state.roomy = true
			return state, { { to = "app:grow", msg = { width = msg.width, height = CHAT.height } } }
		end
	elseif msg.msg == "query" then
		state.query = msg.value or ""
	elseif msg.open then
		-- A click wakes its agent; a package or an agent only shows the chat.
		local sends = open(state, msg.open)
		table.insert(sends, waking(msg.open.chat))
		return state, sends
	elseif msg.tight then
		-- Its window asks for room again.
		local chat = current(state)
		if chat then
			chat.room = (chat.room or 0) + 1
		end
		return state, nil
	elseif msg.action == "favorite" then
		state.refused = if msg.ok then nil else msg.error
		return state, nil
	elseif msg.favorite then
		return state, { { to = "provider:chat", msg = { favorite = msg.favorite, on = msg.on == true } } }
	elseif msg.started then
		-- The first prompt of the chat of that number started its session.
		local number = window_number(msg.cwd)
		state.roomy = true
		if number then
			state.current = msg.started
			state.last = math.max(state.last, msg.started)
			table.insert(state.chats, 1, { n = msg.started, window = number, chat = msg.chat, title = first_line(msg.prompt or "") })
			return state, { { to = "app:grow", msg = CHAT }, revoke(number) }
		end
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg.msg == "link" then
		if string.match(msg.url or "", "^https?://") then
			return state, { { to = "app:open", msg = msg.url } }
		end
	elseif msg.forget then
		return forget(state, msg.forget, msg.window)
	end
	return nil, nil
end

return mod<<State>> {
	-- It may start agents (providers/chat), and the windows they write may
	-- not: those can't message it or its chat.
	guarded = true,

	agents = { commands = COMMANDS, tells = tells, question = question },

	window = { titlebar = "hidden", traffic_lights = { x = 14, y = 14 }, size = { width = LAUNCHER.width, height = LAUNCHER.height }, min_size = { width = 640, height = LAUNCHER.height }, remember = "first", stay_open = true },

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
			state.roomy = false
		end
		state.reopens = true
		state.placed = state.placed or {}
		state.refused = nil
		state.chats = state.chats or {}
		for _, chat in state.chats do
			chat.window = chat.window or chat.n
		end
		state.query = state.query or ""
		state.history = state.history == true
		state.alone = state.alone == true
		state.sidebar = state.sidebar ~= false
		state.heard = state.heard or 0
		state.roomy = state.roomy == true
		-- The panel opens closed.
		state.tools = false
		local sends: { any } = { shared(state) }
		local left = restored and current(state)
		-- One behind Earlier Chats isn't seen, so its agent waits.
		if left and not state.history then
			table.insert(sends, waking(left.chat))
		end
		return state, sends
	end,

	subscribe = { "simple/open", "app/suggested" },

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
		local shown = chat and window_of(app, chat.window)
		local place = (shown and shown.props) or {}
		-- An agent may show only tabs, and no window of the chat's own.
		local written = chat ~= nil and has_window(app, chat.window)
		-- What of it is not in windows of its own (components/window-places).
		local placed = written and chat and state.placed[chat.chat]
		local out: { [string]: boolean } = if placed then placed.out else {}
		local panes: { any } = if placed then placed.panes else {}
		local main_view = written and place.window ~= false and not out.main
		local tabs: { any } = {}
		for _, tab in if written and type(place.tabs) == "table" then place.tabs else {} do
			if type(tab) ~= "table" or not out[`tab-{tab.id}`] then
				table.insert(tabs, tab)
			end
		end
		local there = main_view or #panes > 0
		local beside = there and not state.alone and not state.history
		-- Only packages add these; without one nothing of them shows.
		local regions: any = app.regions or {}
		local function filled(region: string): boolean
			return #(regions[region] or {}) > 0
		end
		local has_sidebar = filled "sidebar"
		local agent_tabs = #tabs > 0
		local has_tabs = filled "right" or agent_tabs
		-- A chat's agent can be asked for one.
		local has_panel = has_tabs or chat ~= nil
		local wanted = state.panel == true or (has_tabs and state.panel == nil)
		local has_status = filled "status" or filled "status-right"
		-- A launcher has no room for it; its button makes some.
		local launcher = chat == nil and (app.window.height or CHAT.height) < 300
		local sidebar = has_sidebar and state.sidebar and not launcher
		local status = has_status and not launcher
		-- In a window too narrow for it too, its button makes room.
		local beside_panel = (if sidebar then SIDEBAR else 0) + (if beside then BOTH_BESIDE_PANEL else BESIDE_PANEL)
		local panel = has_panel and wanted and not launcher and (app.window.width or CHAT.width) >= beside_panel + PANEL
		local live = chat and record(app, chat.chat)
		-- What packages show takes, once there is room.
		local around = (if has_sidebar and state.sidebar then SIDEBAR else 0) + (if has_panel and wanted then PANEL else 0)
		local plugin_titles: { [string]: string } = {}
		for _, kind in app.kinds do
			local name = string.match(kind.kind, "^mod:(.+)$")
			if name and table.find(regions.right or {}, name) then
				plugin_titles[name] = kind.title
			end
		end
		local mac = app.window.platform == "macos" and not app.window.fullscreen
		local title = if state.history then "Earlier chats" elseif chat then title_of(live, chat) else nil

		local talk = simple_chat { app = app, launcher = launcher, room = "room", seat = n, window = chat and chat.window, locates = app.location ~= nil and app.location.available == true, chat = chat and chat.chat, started = { started = n }, link = "link", ideas = state.ideas, suggested = if state.suggested and state.suggested.seat == n then state.suggested else nil }
		local body: any
		if state.history then
			body = past(state, app)
		else
			body = beside_chat(app, n, (chat and chat.room) or 0, chat and chat.window, talk, there and { main = main_view, panes = panes }, beside, place, {
				width = (if sidebar then SIDEBAR else 0) + (if panel then PANEL else 0),
				height = if status then STATUS else 0,
				wanted = around,
			})
		end
		-- What shows around the chat leaves it no more than a chat's own width.
		local tight = (app.window.width or ROOM.width) - (if sidebar then SIDEBAR else 0) - (if panel then PANEL else 0) <= CHAT.width
		local lights = ui.row { width = if mac then 76 else 0, shrink = false }
		local toggle = has_sidebar and icon_button { icon = "panel-left", size = "small", tooltip = if sidebar then "Hide the sidebar" else "Show the sidebar", msg = { sidebar = not sidebar } }
		local with_panel = math.max(beside_panel, (if sidebar then SIDEBAR else 0) + CHAT.width) + PANEL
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
				there and state.alone and icon_button { icon = "eye", size = "small", tooltip = "Show the window again (⌘\\)", msg = "alone" },
				window_places {
					id = "places",
					chat = chat and chat.chat,
					mod = if shown and written and chat then `window-{chat.window}` else nil,
					title = shown and shown.title,
					place = place,
					taken = around,
					room = ROOM.width,
					hidden = state.history,
				},
				live and not state.history and star(live.id, live.favorite == true),
				simple_ideas { id = "ideas", app = app, found = "ideas", topics = state.chats },
				-- Drawn in Earlier Chats too, to hear an agent open it from there.
				chat and chat_export { id = `export-{chat.n}`, hidden = state.history, chat = chat.chat, title = title_of(live, chat), mac = app.window.platform == "macos" },
				app.accounts and simple_accounts { id = "accounts", accounts = app.accounts, chats = parties(state, app) },
				mcp_servers { id = "tools", mcp = app.mcp },
				icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = state.history, msg = "history" },
				icon_button { icon = "square-pen", size = "small", tooltip = "New chat (⌘N)", msg = "new" },
				has_panel and not panel and icon_button {
					icon = "panel-right",
					size = "small",
					tooltip = "Show the panel",
					-- Lit when an agent's tabs are behind it.
					active = agent_tabs,
					msg = { panel = true, width = with_panel },
				},
			},
			state.refused and ui.row { class = "simple-refused", shrink = false, justify = "center", ui.text { state.refused, size = "small", tone = "warning", wrap = true } },
			body,
			room_check { id = "room", tight = tight },
			state.room and make_room { id = `asked-{state.room}`, width = ROOM.width + around, height = ROOM.height + (if has_status then STATUS else 0) },
			-- As a chat's first tab shows; its window asks for more itself.
			chat and agent_tabs and wanted and not there and make_room { id = `room-{n}-{chat.room or 0}`, width = with_panel, height = CHAT.height },
			status and ui.row {
				class = "simple-status",
				-- Set, so the regions hide the mods that don't fit.
				height = STATUS,
				shrink = false,
				align = "center",
				justify = "between",
				gap = "large",
				ui.region { name = "status", direction = "row", gap = "large" },
				ui.region { name = "status-right", direction = "row", gap = "large", justify = "end" },
			},
		}
		-- Always the same split, so the chat stays where it is as they come.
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
			ui.pane {
				class = "simple-panel",
				size = PANEL,
				reset = PANEL,
				min = 240,
				max = 640,
				fixed = true,
				visible = panel,
				lazy = true,
				gap = "none",
				side_panel {
					id = "side",
					plugins = regions.right or {},
					titles = plugin_titles,
					chat = chat and chat.chat,
					live = live ~= nil and live.status == "live",
					prompts = prompts(live and live.view),
					newest = live and live.view and live.view.newest,
					mod = if written and chat then `window-{chat.window}` else nil,
					listed = tabs,
					hide = { panel = false },
				},
			},
		}
	end,
}
