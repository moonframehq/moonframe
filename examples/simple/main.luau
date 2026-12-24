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

local account_asks = use "account-asks"
local chat_export = use "chat-export"
local chat_share = use "chat-share"
local chat_stage = use "chat-stage"
local chat_star = use "chat-star"
local favorite_pills = use "favorite-pills"
local icon_button = use "icon-button"
local make_room = use "make-room"
local mcp_servers = use "mcp-servers"
local open_copy = use "open-copy"
local past_list = use "past-list"
local received_chat = use "received-chat"
local room_check = use "room-check"
local saved_uis = use "saved-uis"
local segmented = use "segmented"
local side_panel = use "side-panel"
local simple_chat = use "simple-chat"
local simple_ideas = use "simple-ideas"
local state_keeper = use "state-keeper"
local status_line = use "status-line"
local ui_bookmark = use "ui-bookmark"
local went_back = use "went-back"
local window_places = use "window-places"

-- `n` is its place in this window's list, `window` the number of the window
-- its agent writes: the chat provider gives those out, for every window of
-- the app and every launch.
-- `room` counts the times it was opened with no room for its window.
type Chat = { n: number, window: number, chat: string, title: string?, room: number? }

type State = {
	-- The chat shown; nil for a new one.
	current: number?,
	-- The chat someone sent that shows instead (`app.chat.copies`).
	copy: string?,
	-- The saved UI a new chat starts from: opened beside it, or to copy.
	opened: string?,
	seed: string?,
	-- What Simple opens with: `last`, `new` or the id of a saved UI.
	start: string,
	-- The version the window of the chat `n` went back to, and from which.
	back: { title: string, version: string, replaced: string, n: number }?,
	-- Earlier Chats shows the saved UIs.
	shelf: boolean,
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
	panel_width: number?, -- as the user dragged it
	-- The chats with an empty tab in it, and the tabs each has beside it.
	blank: { [string]: { [string]: boolean } }?,
	-- How often an agent asked for room, each once acted on by its size.
	room: number?,
	-- The window has grown past the launcher, so closing Earlier Chats
	-- leaves it as it is rather than giving the room back.
	roomy: boolean,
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
	placed: { [string]: { views: { any }, panes: { any }, tabs: { [string]: boolean }?, out: { [string]: boolean } } },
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
		{ label = "Open a Copy…", msg = "open-copy", shortcut = "secondary-o" },
		{ label = "Send a Copy…", msg = "send-copy" },
	} },
	{ title = "View", items = {
		{ label = "Earlier Chats", msg = "history", shortcut = "secondary-y" },
		{ label = "Saved UIs", msg = "show-saved", shortcut = "secondary-shift-y" },
		{ label = "Show Only the Chat", msg = "alone", shortcut = "secondary-\\", checked = { alone = true } },
	} },
	{ title = "Window", items = {
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
}

-- What a window is, as its mod's `tab` says, if it is there.
local function kind_of(app: any, name: string): any
	for _, found in app.kinds do
		if found.kind == `mod:{name}` then
			return found
		end
	end
	return nil
end

local function window_of(app: any, number: number): any
	return kind_of(app, `window-{number}`)
end

local function has_window(app: any, number: number): boolean
	return table.find(app.mods, `window-{number}`) ~= nil
end

-- What has this `id`, of the chats, copies or saved UIs in `app.chat`.
local function entry(app: any, list: string, id: string?): any
	for _, one in (app.chat and app.chat[list]) or {} do
		if one.id == id then
			return one
		end
	end
	return nil
end

local function record(app: any, id: string): any
	return entry(app, "chats", id)
end

-- The chat provider's records by `id`, for what goes through every chat.
local function records(app: any): { [string]: any }
	local by_id = {}
	for _, chat in (app.chat and app.chat.chats) or {} do
		by_id[chat.id] = chat
	end
	return by_id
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

-- What the provider keeps of a chat's window.
local function versions_of(app: any, chat: Chat): any
	return app.chat and app.chat.versions and app.chat.versions[`window-{chat.window}`]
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
	{ name = "show_saved_uis", about = "Show the UIs the user saved from their chats.", msg = "show-saved" },
	{ name = "save_ui", about = "Save the window of the chat shown, as it is now, as a UI to start other chats from.", msg = "save-ui", value = "a short name for it" },
	{ name = "use_version", about = "Put the window of the chat shown back to an earlier version. What it is now stays as a version.", msg = "use-version", value = "an `id` in `versions`", asks = true },
	{ name = "open_saved_ui", about = "Show a new chat with a saved UI beside it.", msg = "open-saved", value = "an `id` in `saved_uis`" },
	{ name = "send_copy", about = "Open the panel where the user makes a copy of the chat shown, a file someone else opens in their own Simple.", msg = "send-copy" },
	{ name = "export_debug", about = "Open the panel where the user exports the chat shown for debugging: a zip with all in it, to find what went wrong. Simple cannot open it again.", msg = "export-debug" },
	{ name = "delete_chat", about = "End a chat and take it off the list, for good.", msg = "delete-chat", value = "a chat's `id` in `chats`", asks = true },
	{ name = "add_favorite", about = "Mark a chat as a favorite, offered with each new chat and never dropped for being old.", msg = "add-favorite", value = "a chat's `id` in `chats`" },
	{ name = "remove_favorite", about = "Make a chat no longer a favorite.", msg = "remove-favorite", value = "a chat's `id` in `chats`" },
	{ name = "set_model", about = "Change the model a chat runs on.", msg = "set-model", value = "a chat's `id`, a space, and a choice's `id` in `model.choices`", asks = true },
	{ name = "set_effort", about = "Change how hard a chat's model thinks.", msg = "set-effort", value = "a chat's `id`, a space, and a choice's `id` in `effort.choices`", asks = true },
	{ name = "show_tools", about = "Open the panel of the user's MCP servers, to add one, sign in or turn one off.", msg = "show-tools" },
	{ name = "add_mcp_server", about = "Add an MCP server that every chat gets from now on (chats started before may need starting again). Never one the user did not ask for.", msg = "add-mcp", value = "a preset's `id` in `mcp.presets`, or the server's https URL", asks = true },
}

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
	local told: { [string]: any } = { chats = chats, list_open = state.history, window_hidden = state.alone, saved_uis = app.chat and app.chat.saved }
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
			local versions = versions_of(app, chat)
			told.versions = versions and versions.list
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
	if command == "use_version" then
		for _, chat in state.chats do
			local versions = chat.n == state.current and versions_of(app, chat)
			for _, version in (versions and versions.list) or {} do
				if version.id == value then
					return `Go back to “{version.title}”?`
				end
			end
		end
		return nil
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
		local shown = windows[`mod:window-{chat.window}`]
		-- The opening of the agent's last answer, kept by an ended chat too.
		local reply = live and live.view and live.view.reply
		table.insert(rows, { chat = chat, live = live, title = title_of(live, chat), kind = if shown then shown.title else "Chat", reply = reply, icon = shown and shown.icon, window = shown ~= nil, favorite = index <= marked, selected = chat.n ~= nil and chat.n == state.current })
	end
	return past_list { chats = rows, copies = (app.chat and app.chat.copies) or {}, copy = state.copy, query = state.query }
end

-- The favorites over a new chat (components/favorite-pills).
local function offered(chats: { any }, app: any): Element?
	local by_id = records(app)
	local kept = by_favorite(chats, by_id)
	local pills: { any } = {}
	for _, chat in kept do
		local shown = window_of(app, chat.window)
		table.insert(pills, { chat = chat, title = title_of(by_id[chat.chat], chat), icon = shown and shown.icon })
	end
	return if #pills > 0 then favorite_pills { pills = pills } else nil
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

-- Leaves what shows for an empty new chat, which starts from nothing yet.
local function fresh(state: State)
	state.current = nil
	state.copy = nil
	state.opened = nil
	state.seed = nil
	state.back = nil
end

-- Shows a saved UI beside a new chat, which starts on it.
local function open_saved(state: State, id: string): { any }
	fresh(state)
	state.opened = id
	state.history = false
	state.roomy = true
	return { { to = "app:grow", msg = CHAT } }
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
	fresh(state)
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

-- Shows a chat someone sent.
local function open_received(state: State, id: string): { any }
	fresh(state)
	state.copy = id
	state.history = false
	state.roomy = true
	return {
		{ to = "provider:chat", msg = { show_copy = id } },
		{ to = "app:grow", msg = CHAT },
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
	local shown = current(state)
	if command == "open-saved" then
		return state, open_saved(state, value)
	elseif command == "save-ui" or command == "use-version" then
		local ask = if command == "save-ui" then { save_as = value } else { use = value }
		return state, if shown then { { to = `ui-bookmark#versions-{shown.n}`, msg = ask } } else nil
	end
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
		fresh(state)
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
		local had_copy = state.copy ~= nil
		fresh(state)
		local sends = close_history(state)
		if had_copy then
			sends = sends or {}
			table.insert(sends, { to = "provider:chat", msg = { show_copy = "" } })
		end
		return state, sends
	elseif msg == "history" then
		state.query = ""
		if state.history then
			local back = close_history(state)
			local chat = current(state)
			-- Its agent was left asleep, if the app reopened on the list.
			return state, if chat then { waking(chat.chat) } else back
		end
		state.history = true
		state.shelf = false
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg == "room" then
		state.roomy = true
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg == "alone" then
		state.alone = not state.alone
	elseif msg == "show-chats" or msg == "show-saved" then
		state.history = true
		state.shelf = msg == "show-saved"
		state.query = ""
		return state, { { to = "app:grow", msg = CHAT } }
	elseif msg == "hide-window" or msg == "show-window" then
		state.alone = msg == "hide-window"
		state.history = false
	elseif msg == "show-accounts" then
		return state, { { to = "app:window", msg = { open = "settings-accounts" } } }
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
	elseif msg == "open-copy" then
		return state, { { to = "open-copy#open", msg = "pick" } }
	elseif msg == "export-debug" or msg == "send-copy" then
		local shown = current(state)
		if shown then
			state.history = false
			return state, { { to = if msg == "send-copy" then `chat-share#share-{shown.n}` else `chat-export#export-{shown.n}`, msg = "open" } }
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
		for chat, had in state.blank or {} do
			local now: any = if msg.placed[chat] then msg.placed[chat].tabs else {}
			for tab in now do
				-- A new one takes the empty one's place, for good.
				now = if had[tab] then now else nil
			end
			(state.blank :: any)[chat] = now
		end
	elseif msg.place then
		return state, { { to = PLACES, msg = msg } }
	elseif msg.msg == "place-window" or msg.msg == "place-beside" then
		return state, { { to = PLACES, msg = { place = msg.value, at = string.sub(msg.msg, 7), quiet = true } } }
	elseif type(msg.msg) == "string" and string.match(msg.msg, "^%l+%-%l+$") then
		return run(state, msg.msg, msg.value or "")
	elseif msg.past then
		state.shelf = msg.past == "saved"
	elseif msg.open_ui then
		return state, open_saved(state, msg.open_ui)
	elseif msg.start_with then
		state.start = msg.start_with
	elseif msg.seed ~= nil then
		-- A chat already begun keeps its own window: this is for a new one.
		fresh(state)
		state.seed = msg.seed or nil
		return state, close_history(state)
	elseif msg.went_back ~= nil then
		state.back = msg.went_back and state.current and { title = msg.went_back.title, version = msg.went_back.version, replaced = msg.went_back.replaced, n = state.current } or nil
	elseif msg.undo then
		return state, { { to = `ui-bookmark#versions-{state.current or 0}`, msg = { use = msg.undo, undo = true } } }
	elseif msg.seeded then
		-- What was ticked in the saved UI goes on in the chat's own window.
		return state, { { to = "app:window-restore", msg = { mod = msg.seeded, id = "shown", state = msg.state } } }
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
	elseif msg.blank then
		local blank = state.blank or {}
		blank[msg.blank.chat] = if msg.blank.open then (state.placed[msg.blank.chat] or {} :: any).tabs or {} else nil
		state.blank = blank
	elseif msg.panel ~= nil then
		state.panel = msg.panel == true
		if state.panel then
			state.roomy = true
			return state, { { to = "app:grow", msg = { width = msg.width, height = CHAT.height } } }
		end
	elseif msg.msg == "resized" then
		state.panel_width = msg.sizes[2]
	elseif msg.msg == "query" then
		state.query = msg.value or ""
	elseif msg.opened or msg.copy then
		return state, open_received(state, msg.opened or msg.copy)
	elseif msg.delete_copy then
		if state.copy == msg.delete_copy then
			state.copy = nil
		end
		return state, { { to = "provider:chat", msg = { delete_copy = msg.delete_copy } } }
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
		local sends: { any } = { { to = "app:grow", msg = CHAT } }
		state.roomy = true
		if number then
			local name = `window-{number}`
			table.insert(sends, revoke(number))
			if state.opened then
				table.insert(sends, { to = "app:window-state", msg = { mod = state.opened, id = "shown", reply = { seeded = name } } })
			elseif msg.state then
				table.insert(sends, { to = "app:window-restore", msg = { mod = name, id = "shown", state = msg.state } })
			end
			fresh(state)
			state.current = msg.started
			state.last = math.max(state.last, msg.started)
			table.insert(state.chats, 1, { n = msg.started, window = number, chat = msg.chat, title = first_line(msg.prompt or "") })
		end
		return state, sends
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
		state.start = state.start or "last"
		state.shelf = state.shelf == true
		-- The files that come back start the shell over: not only a launch does.
		state.back = if restored then nil else state.back
		if restored and state.start ~= "last" then
			fresh(state)
			state.last += 1
			state.history = false
			state.opened = if state.start ~= "new" then state.start else nil
		end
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
		if state.copy then
			table.insert(sends, { to = "provider:chat", msg = { show_copy = state.copy } })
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
		local copy = entry(app, "copies", state.copy)
		local written = chat ~= nil and has_window(app, chat.window)
		local shown = chat and window_of(app, chat.window)
		-- A saved UI beside a new chat, unless it was deleted since.
		local opened: any = not chat and not copy and entry(app, "saved", state.opened)
		if opened and not table.find(app.mods, opened.id) then
			opened = nil
		end
		local window_mod = if copy and copy.window and table.find(app.mods, `received:{copy.id}`) ~= nil then `received:{copy.id}` elseif written and chat then `window-{chat.window}` elseif opened then opened.id else nil
		local opened_kind = opened and kind_of(app, opened.id)
		local raw_place = if copy and window_mod then app.received and app.received[window_mod] elseif opened then opened_kind and opened_kind.props else shown and shown.props
		local place = if type(raw_place) == "table" then raw_place else {}
		-- What of it is not in windows of its own (components/window-places).
		local placed = written and chat and state.placed[chat.chat]
		local out: { [string]: boolean } = if placed then placed.out else {}
		local panes: { any } = if placed then placed.panes else {}
		local main_view = if opened then true else window_mod ~= nil and place.window ~= false and not out.main
		local tabs: { any } = {}
		for _, tab in if window_mod ~= nil and type(place.tabs) == "table" then place.tabs else {} do
			if type(tab) ~= "table" or not out[`tab-{tab.id}`] then
				table.insert(tabs, tab)
			end
		end
		-- An agent may show only tabs, and no window of the chat's own.
		local there = main_view or #panes > 0
		local seed: any = if opened then opened else not chat and not copy and entry(app, "saved", state.seed)
		local versions = chat and written and versions_of(app, chat)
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
		local launcher = chat == nil and not copy and not opened and (app.window.height or CHAT.height) < 300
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
		local title = if chat then title_of(live, chat) elseif copy then copy.title elseif opened then opened.name else nil

		local blank = chat ~= nil and state.blank ~= nil and state.blank[chat.chat] ~= nil
		local talk = simple_chat { app = app, blank = blank and panel, launcher = launcher, room = "room", seat = n, window = chat and chat.window, locates = app.location ~= nil and app.location.available == true, chat = chat and chat.chat, started = { started = n }, link = "link", ideas = state.ideas, suggested = if state.suggested and state.suggested.seat == n then state.suggested else nil, saved = app.chat and app.chat.saved, seed = seed and { id = seed.id, name = seed.name, linked = opened ~= nil } or nil }
		local working = live and live.view and live.view.status == "working"
		-- What shows around the chat leaves it this wide.
		local middle = (app.window.width or ROOM.width) - (if sidebar then SIDEBAR else 0) - (if panel then PANEL else 0)
		local body: any
		local around_now = { width = (if sidebar then SIDEBAR else 0) + (if panel then PANEL else 0), height = if status then STATUS else 0, wanted = around }
		if state.history then
			body = if state.shelf then saved_uis { id = "saved", start = state.start, kinds = app.kinds, width = middle } else past(state, app)
		elseif copy then
			body = chat_stage { app = app, n = `copy-{copy.id}`, mod = window_mod, talk = received_chat { copy = copy, link = "link" }, there = there, shown = beside, place = place, taken = around_now, roomy = ROOM, chat = CHAT }
		else
			body = chat_stage { app = app, n = n, room = chat and chat.room, mod = if chat then `window-{chat.window}` elseif opened then opened.id else nil, talk = talk, there = there, main = not chat or main_view, panes = panes, shown = beside, place = place, roomy = ROOM, chat = CHAT, taken = around_now }
		end
		local lights = ui.row { width = if mac then 76 else 0, shrink = false }
		local toggle = has_sidebar and icon_button { icon = "panel-left", size = "small", tooltip = if sidebar then "Hide the sidebar" else "Show the sidebar", msg = { sidebar = not sidebar } }
		local with_panel = math.max(beside_panel, (if sidebar then SIDEBAR else 0) + CHAT.width) + PANEL
		-- Over the window and the panel alike.
		local bar = ui.row {
			class = "simple-bar",
			state = if beside or panel then "joined" else nil,
			drag = true,
			height = 40,
			shrink = false,
			align = "center",
			not sidebar and lights,
			not sidebar and toggle,
			not chat and not copy and not state.history and offered(all_chats(state, app), app),
			ui.spacer(),
			state.history and segmented { small = true, event = "past", selected = if state.shelf then "saved" else "chats", options = { { id = "chats", label = "Chats" }, { id = "saved", label = "Saved UIs", icon = "bookmark" } } },
			title and not state.history and ui.text { title, size = "small", tone = "muted", truncate = true },
			ui.spacer(),
			there and state.alone and icon_button { icon = "eye", size = "small", tooltip = "Show the window again (⌘\\)", msg = "alone" },
			window_places { id = "places", chat = chat and chat.chat, mod = if shown and written and chat then `window-{chat.window}` else nil, title = shown and shown.title, place = place, taken = around, room = ROOM.width, width = app.window.width, hidden = state.history },
			chat and versions and ui_bookmark { id = `versions-{chat.n}`, hidden = state.history, chat = chat.chat, title = title_of(live, chat), mod = `window-{chat.window}`, version = versions, busy = working, icon = shown and shown.icon },
			live and not state.history and chat_star { chat = live.id, on = live.favorite },
			simple_ideas { id = "ideas", app = app, found = "ideas", topics = state.chats },
			-- Drawn in Earlier Chats too, to hear an agent open them from there.
			chat and chat_share { id = `share-{chat.n}`, hidden = state.history, chat = chat.chat, title = title_of(live, chat), mod = if written then `window-{chat.window}` else nil, mac = app.window.platform == "macos" },
			chat and chat_export { id = `export-{chat.n}`, hidden = state.history, chat = chat.chat, title = title_of(live, chat), mac = app.window.platform == "macos" },
			app.accounts and account_asks { accounts = app.accounts, chats = state.chats, live = (app.chat and app.chat.chats) or {} },
			mcp_servers { id = "tools", mcp = app.mcp },
			icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = state.history, msg = "history" },
			icon_button { icon = "square-pen", size = "small", tooltip = "New chat (⌘N)", msg = "new" },
			icon_button { icon = "settings", size = "small", tooltip = if app.accounts and app.accounts.unsaved then "Settings: an account change is not saved" else "Settings (⌘,)", tone = if app.accounts and app.accounts.unsaved then "danger" else nil, to = "app:window", msg = { open = "settings-accounts" } },
			has_panel and not launcher and icon_button {
				icon = "panel-right",
				size = "small",
				tooltip = if panel then "Hide the panel" else "Show the panel",
				-- Lit while it shows, and when an agent's tabs are behind it.
				active = panel or agent_tabs,
				msg = if panel then { panel = false } else { panel = true, width = with_panel },
			},
		}
		local main = ui.column {
			grow = true,
			gap = "none",
			state.refused and ui.row { class = "simple-refused", shrink = false, justify = "center", ui.text { state.refused, size = "small", tone = "warning", wrap = true } },
			body,
			chat and versions and state_keeper { id = `keep-{chat.window}-{versions.current}-{if working then "on" else "off"}`, chat = chat.chat, mod = `window-{chat.window}`, version = versions.current },
			-- Until the window is another again: there is nothing to undo then.
			state.back and state.back.n == state.current and versions and versions.current == state.back.version and not state.history and went_back { title = state.back.title, replaced = state.back.replaced },
			open_copy { id = "open" },
			room_check { id = "room", tight = middle <= CHAT.width },
			state.room and make_room { id = `asked-{state.room}`, width = ROOM.width + around, height = ROOM.height + (if has_status then STATUS else 0) },
			-- As a chat's first tab shows; its window asks for more itself.
			window_mod and agent_tabs and wanted and not there and make_room { id = `room-{if copy then `copy-{copy.id}` else n}-{(chat and chat.room) or 0}`, width = with_panel, height = CHAT.height },
			status and status_line { height = STATUS },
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
			ui.pane {
				min = 280,
				gap = "none",
				bar,
				ui.hsplit {
					id = "panel",
					resize = "resized",
					ui.pane { min = 280, gap = "none", main },
					ui.pane {
						class = "simple-panel",
						size = state.panel_width or PANEL,
						reset = PANEL,
						min = 240,
						max = 640,
						fixed = true,
						visible = panel,
						lazy = true,
						gap = "none",
						side_panel { id = "side", width = state.panel_width or PANEL, plugins = regions.right or {}, titles = plugin_titles, chat = chat and chat.chat, blank = blank, mod = window_mod, listed = tabs },
					},
				},
			},
		}
	end,
}
