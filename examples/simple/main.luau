-- Simple's shell: one chat, and beside it whatever that chat's agent built.
--
-- Each chat has a number; its window is the mod `window-<number>` that the
-- agent writes in the user's own `mods` folder (components/simple-chat tells it how). The
-- shell shows it as soon as it is there and puts the chat where the mod's
-- `tab.props` says. The chat is the shell's, not the window's, so a window
-- that breaks never takes away the means to mend it.

local icon_button = use "icon-button"
local simple_chat = use "simple-chat"
local window_frame = use "window-frame"

type Chat = { n: number, chat: string, title: string? }

type State = {
	-- The chat shown; nil for a new one, numbered as it starts.
	current: number?,
	-- The highest number given out: never used again, as its window may stay.
	last: number,
	-- Started chats, newest first.
	chats: { Chat },
	history: boolean,
	query: string,
	-- Only the chat, for a window that is in the way.
	alone: boolean,
}

-- What the app's window grows to as a chat's window first shows.
local ROOM = { width = 1180, height = 760 }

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

-- The number a new chat gets: past every one used, and every window there is.
local function next_number(state: State, app: any): number
	local last = state.last
	for _, name in app.mods do
		local n = tonumber(string.match(name, "^window%-(%d+)$") or "")
		if n and n > last then
			last = n
		end
	end
	return last + 1
end

-- What the chat `n` shows beside it, as its mod's `tab` says, if it has one.
local function window_of(app: any, n: number): any
	local kind = `mod:window-{n}`
	for _, found in app.kinds do
		if found.kind == kind then
			return found
		end
	end
	return nil
end

local function has_window(app: any, n: number): boolean
	return table.find(app.mods, `window-{n}`) ~= nil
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

local function past(state: State, app: any): Element
	local rows: { any } = {}
	local query = string.lower(state.query)
	for _, chat in state.chats do
		local title = title_of(app, chat)
		local shown = window_of(app, chat.n)
		local kind = if shown then shown.title else "Chat"
		if query == "" or string.find(string.lower(`{title} {kind}`), query, 1, true) then
			local live = record(app, chat.chat)
			local working = live and live.status == "live" and live.view and live.view.status == "working"
			table.insert(rows, ui.row {
				key = `past-{chat.n}`,
				class = "past-row",
				height = 40,
				shrink = false,
				align = "center",
				selected = chat.n == state.current,
				msg = { open = chat.n },
				ui.row {
					width = 22,
					justify = "center",
					ui.icon { name = if shown and shown.icon then shown.icon else "message-square", tone = if shown then "accent" else "muted" },
				},
				ui.text { title, truncate = true },
				ui.spacer(),
				working and ui.icon { name = "loader-circle", size = "small", spin = true },
				ui.text { kind, size = "small", tone = "muted" },
				icon_button { icon = "trash-2", size = "small", tooltip = "Delete this chat", msg = { forget = chat.n } },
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

-- The chat, and the window of chat `n` where its `place` puts it. The chat is
-- always the same pane of the same splits, with room for the window on each
-- side of it, so the window slides in and the chat only moves over.
local function beside_chat(app: any, n: number, talk: any, there: boolean, shown: boolean, place: any): any
	local side = place.chat or "right"
	local width = math.clamp(tonumber(place.width) or 360, 280, 640)
	local height = math.clamp(tonumber(place.height) or 260, 160, 600)
	-- Its own id, so each chat's window keeps its state and asks once for room.
	local content = there and window_frame { id = `w{n}`, mod = `window-{n}`, width = ROOM.width, height = ROOM.height, small = place.small == true }
	if side == "float" and shown then
		return ui.column {
			grow = true,
			gap = "none",
			content,
			ui.column { class = "floating-chat", width = width, height = height + 140, float = { at = "bottom-right", inset = 16 }, talk },
		}
	end
	-- How far it slides: what the chat leaves once the app's window has grown.
	local wide = app.window.width or ROOM.width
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
			min = 140,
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

return mod<<State>> {
	window = { titlebar = "hidden", traffic_lights = { x = 14, y = 14 }, size = { width = 680, height = 480 } },

	about = {
		version = "0.1",
		description = "A small chat whose agent builds the window you need.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = MENUS,

	init = function(previous: any)
		local state = previous or {}
		state.last = state.last or 0
		state.chats = state.chats or {}
		state.query = ""
		state.history = false
		state.alone = state.alone == true
		return state
	end,

	update = function(state, msg)
		if msg == "new" then
			state.current = nil
			state.history = false
		elseif msg == "history" then
			state.history = not state.history
			state.query = ""
		elseif msg == "alone" then
			state.alone = not state.alone
		elseif type(msg) ~= "table" then
			return
		elseif msg.msg == "query" then
			state.query = msg.value or ""
		elseif msg.open then
			state.current = msg.open
			state.history = false
		elseif msg.started then
			-- The first prompt of the chat of that number started its session.
			state.current = msg.started
			state.last = math.max(state.last, msg.started)
			table.insert(state.chats, 1, { n = msg.started, chat = msg.chat, title = first_line(msg.prompt or "") })
		elseif msg.msg == "link" then
			if string.match(msg.url or "", "^https?://") then
				return state, { { to = "app:open", msg = msg.url } }
			end
		elseif msg.forget then
			for index, chat in state.chats do
				if chat.n == msg.forget then
					table.remove(state.chats, index)
					if state.current == chat.n then
						state.current = nil
					end
					return state, { { to = "provider:chat", msg = { close = chat.chat } } }
				end
			end
		end
	end,

	view = function(state, app)
		local n = state.current or next_number(state, app)
		local chat: Chat? = nil
		for _, kept in state.chats do
			if kept.n == n then
				chat = kept
			end
		end
		local there = chat ~= nil and has_window(app, n)
		local beside = there and not state.alone and not state.history
		local shown = window_of(app, n)
		local place = (shown and shown.props) or {}
		local mac = app.window.platform == "macos" and not app.window.fullscreen
		local title = if state.history then "Earlier chats" elseif chat then title_of(app, chat) else nil

		local talk = simple_chat { window = n, locates = app.location ~= nil and app.location.available == true, chat = chat and chat.chat, started = { started = n }, link = "link" }
		local body: any
		if state.history then
			body = past(state, app)
		else
			body = beside_chat(app, n, talk, there, beside, place)
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "simple-bar",
				state = if beside then "joined" else nil,
				drag = true,
				height = 40,
				shrink = false,
				align = "center",
				ui.row { width = if mac then 76 else 0, shrink = false },
				ui.spacer(),
				title and ui.text { title, size = "small", tone = "muted", truncate = true },
				ui.spacer(),
				there and state.alone and icon_button { icon = "panel-left", size = "small", tooltip = "Show the window again (⌘\\)", msg = "alone" },
				icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = state.history, msg = "history" },
				icon_button { icon = "square-pen", size = "small", tooltip = "New chat (⌘N)", msg = "new" },
			},
			body,
		}
	end,
}
