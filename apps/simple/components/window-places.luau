-- Where each view of a chat's window shows: beside the chat, or in a window
-- of its own. The agent's one file can draw several (its window itself, the
-- panes and the tabs it lists in `tab.props`), and each is the same mounted
-- copy wherever it shows, so moving one keeps what is typed, open and
-- running in it.
--
-- A pane goes beside the window while there is room for both as it first
-- shows, else in a window of its own; from then on it is where the user or
-- the agent puts it. The shell lays out what is beside the chat, from what
-- this tells it (`placed`); this opens and closes the windows. Those of a
-- chat stay open while another one shows.

local icon_button = use "icon-button"
local segmented = use "segmented"
local simple_once = use "simple-once"

type At = "beside" | "window" | "hidden"

-- `where` is what the agent asked for as it was placed; `fits` whether there
-- was room beside the window then; `min` and `order` are as listed;
-- `away` that its window went with the app, to open again as its chat shows.
type Placed = { at: At, title: string, where: string?, fits: boolean, min: number, order: number, away: boolean? }

type State = {
	-- By chat, then by view: `main`, `pane-<id>`, `tab-<id>`.
	chats: { [string]: { [string]: Placed } },
	-- The mod that draws each chat's.
	mods: { [string]: string },
	open: boolean,
	-- Counts the times views were placed, so each time is asked once.
	asked: number,
	-- The chat last shown, whose windows came forward as it did, and the
	-- times the chat shown changed, so each is told once.
	shown: string?,
	turned: number,
}

type Props = {
	id: string?,
	chat: string?,
	mod: string?,
	title: string?,
	place: any,
	-- What packages and the panel take from the app's window, and how wide it
	-- grows for a chat's window besides.
	taken: number,
	room: number,
	-- How wide the app's window is now.
	width: number?,
	hidden: boolean?,
}

type View = { key: string, title: string, where: string?, min: number, order: number, width: number, height: number, props: any }

-- Panes and tabs an agent may list.
local MOST = 8
-- What the window's own view keeps beside panes, and what a pane needs,
-- unless the agent says.
local MAIN_MIN, PANE_MIN = 460, 480
local SIZE = { width = 1000, height = 720 }

local function number(value: any, default: number, least: number, most: number): number
	return math.clamp(tonumber(value) or default, least, most)
end

-- The copy of the mod a view is, from its key, as components/window-frame and
-- components/side-panel mount it.
local function copy_of(key: string): string
	local tab = string.match(key, "^tab%-(.+)$")
	return if key == "main" then "shown" elseif tab then `chat-{tab}` else key
end

-- The views the chat's file draws, only those that are well formed.
local function views_of(props: Props): { View }
	local out: { View } = {}
	local place = props.place or {}
	if not props.mod or not props.chat then
		return out
	end
	if place.window ~= false then
		table.insert(out, { key = "main", title = props.title or "Window", min = 0, order = 0, width = SIZE.width, height = SIZE.height, props = { shown = true } })
	end
	for _, kind in { "pane", "tab" } do
		local listed = place[kind .. "s"]
		local known: { [string]: boolean } = {}
		local count = 0
		for _, one in if type(listed) == "table" then listed else {} do
			local id = type(one) == "table" and one.id
			if type(id) == "string" and string.match(id, "^[%w%-]+$") and #id <= 32 and not known[id] and count < MOST then
				known[id] = true
				count += 1
				local pane = kind == "pane"
				local min = number(one.min, PANE_MIN, 200, 1600)
				table.insert(out, {
					key = `{kind}-{id}`,
					title = if type(one.title) == "string" and one.title ~= "" then string.sub(one.title, 1, 80) else id,
					where = if pane and (one.where == "window" or one.where == "beside") then one.where else nil,
					min = if pane then min else 0,
					order = count,
					width = number(one.width, if pane then math.max(min, SIZE.width) else 420, 240, 2400),
					height = number(one.height, SIZE.height, 200, 1600),
					props = if pane then { pane = id } else { tab = id },
				})
			end
		end
	end
	return out
end

local function open(state: State, chat: string, view: View, focus: boolean): any
	-- No chat is beside it there, whichever view it is.
	local props = table.clone(view.props)
	props.alone = true
	return {
		to = "app:window",
		msg = {
			open = state.mods[chat],
			id = copy_of(view.key),
			props = props,
			title = view.title,
			size = { width = view.width, height = view.height },
			focus = focus,
			closed = { closed = view.key, chat = chat },
		},
	}
end

-- The window of an open one comes forward as it is: no `size`, which
-- would grow one the user made smaller.
local function raise(state: State, chat: string, view: View): any
	local ask = open(state, chat, view, false)
	ask.msg.size = nil
	return ask
end

-- The chat on screen: none while Earlier Chats covers it, so coming back
-- to it brings its windows forward too.
local function on_screen(props: Props): string?
	return if props.hidden then nil else props.chat
end

local function close(state: State, chat: string, key: string): any
	return { to = "app:window", msg = { close = state.mods[chat], id = copy_of(key) } }
end

-- What the shell lays out (`panes` beside the chat, and what is `out`), its
-- `tabs` wherever they show, and what it tells the agent (`views`), by chat.
local function placed(state: State): any
	local chats: { [string]: any } = {}
	for chat, kept in state.chats do
		local views: { { id: string, title: string, at: string } } = {}
		local panes: { { key: string, title: string, min: number, order: number } } = {}
		local tabs: { [string]: boolean } = {}
		local out: { [string]: boolean } = {}
		for key, view in kept do
			table.insert(views, { id = key, title = view.title, at = view.at })
			if string.sub(key, 1, 4) == "tab-" then
				tabs[key] = true
			end
			if view.at ~= "beside" then
				out[key] = true
			elseif string.sub(key, 1, 5) == "pane-" then
				table.insert(panes, { key = key, title = view.title, min = view.min or PANE_MIN, order = view.order or 0 })
			end
		end
		table.sort(views, function(a: { id: string }, b: { id: string })
			return a.id < b.id
		end)
		table.sort(panes, function(a: { order: number }, b: { order: number })
			return a.order < b.order
		end)
		chats[chat] = { views = views, panes = panes, tabs = tabs, out = out }
	end
	return { to = "parent", msg = { placed = chats } }
end

local function find(props: Props, key: string): View?
	for _, view in views_of(props) do
		if view.key == key then
			return view
		end
	end
	return nil
end

-- Puts a view of the chat shown somewhere, `focus` when the user asked.
local function put(state: State, props: Props, key: string, at: At, focus: boolean): { any }
	local chat = props.chat
	local views: { [string]: Placed } = (chat and state.chats[chat]) or {}
	local now: Placed? = views[key]
	local view = find(props, key)
	if not chat or not now or not view or (at == "hidden" and string.sub(key, 1, 5) ~= "pane-") then
		return {}
	end
	local before = now.at
	now.at = at
	now.away = nil
	local sends = { placed(state) }
	if at == "window" then
		-- Again raises it.
		table.insert(sends, open(state, chat, view, focus))
	elseif before == "window" then
		table.insert(sends, close(state, chat, key))
	end
	return sends
end

-- Brings the windows of the chat that now shows in front of the app's
-- others, the keyboard staying in the chat. Those that went with the app
-- open again by themselves (`unplaced`), and `opened`, which just did, are
-- in front already. Placing views may be heard first and tells this too:
-- told twice, it does it once.
local function shown(state: State, props: Props, chat: string?, opened: { [string]: boolean }?): { any }
	local was = state.shown
	state.turned += 1
	state.shown = chat
	if not chat or chat == was or chat ~= on_screen(props) or not state.mods[chat] then
		return {}
	end
	local sends: { any } = {}
	for key, now in state.chats[chat] or {} do
		local view = if now.at == "window" and not now.away and not (opened and opened[key]) then find(props, key) else nil
		if view then
			table.insert(sends, raise(state, chat, view))
		end
	end
	return sends
end

-- How wide what is beside the chat is, once the app's window has grown for it.
local function beside(state: State, props: Props, app: any): number
	local place = props.place or {}
	local window = (app and app.window) or {}
	local width = window.width or props.room + props.taken
	if not place.small and not (props.chat and state.chats[props.chat]) then
		local grown = props.room + props.taken
		for _, display in (app and app.displays) or {} do
			if display.id == window.display then
				grown = math.min(grown, display.width)
			end
		end
		width = math.max(width, grown)
	end
	local side = place.chat or "right"
	local chat = if side == "bottom" or side == "float" then 0 else number(place.width, 360, 280, 640)
	return width - props.taken - chat
end

-- Whether a pane whose window closes fits beside the chat now. Only the chat
-- shown says what else takes room; another's goes by when it was placed.
local function fits_now(state: State, props: Props, chat: string, key: string): boolean
	local views = state.chats[chat]
	if chat ~= props.chat or not props.width then
		return views[key].fits
	end
	local place = props.place or {}
	local room = beside(state, props, { window = { width = props.width } })
	for other, view in views do
		if other ~= key and view.at == "beside" then
			room -= if other == "main" then number(place.min, MAIN_MIN, 200, 1600) else view.min
		end
	end
	return room >= views[key].min
end

-- What has to be placed: views not placed yet, those the agent now wants
-- elsewhere, and those it no longer lists.
local function unplaced(state: State, props: Props, app: any): { any }?
	local chat = props.chat
	if not chat or not props.mod then
		return nil
	end
	local now: { [string]: Placed } = state.chats[chat] or {}
	local views = views_of(props)
	local place = props.place or {}
	local room = beside(state, props, app)
	local main: Placed? = now.main
	if place.window ~= false and not (main and main.at == "window") then
		room -= number(place.min, MAIN_MIN, 200, 1600)
	end
	local listed: { [string]: boolean } = {}
	for _, view in views do
		listed[view.key] = true
		local there = now[view.key]
		if there and there.at == "beside" and there.where == view.where then
			room -= view.min
		end
	end
	local changes: { any } = {}
	for _, view in views do
		local there = now[view.key]
		if not there or there.where ~= view.where then
			-- Only a pane goes out by itself, never the window or a tab.
			local fits = string.sub(view.key, 1, 5) ~= "pane-" or room >= view.min
			local at = view.where or (if fits then "beside" else "window")
			if at == "beside" then
				room -= view.min
			end
			table.insert(changes, { key = view.key, at = at, fits = fits })
		elseif there.away then
			table.insert(changes, { key = view.key, at = "window", fits = there.fits })
		elseif there.title ~= view.title or there.min ~= view.min or there.order ~= view.order then
			-- Listed otherwise now; it stays where it is.
			table.insert(changes, { key = view.key, listed = true })
		end
	end
	for key in now do
		if not listed[key] then
			table.insert(changes, { key = key, gone = true })
		end
	end
	return if #changes > 0 then changes else nil
end

return component {
	title = "Window Places",
	category = "Simple",
	icon = "picture-in-picture-2",
	description = "Which of a chat's views show beside it and which in windows of their own, with the button to move them.",
	when = "Simple's shell only.",
	props = {
		["chat"] = "the chat shown, once started",
		["mod"] = "its window, once written",
		["title"] = "what the window is called",
		["place"] = "the window's `tab.props`: `panes`, `tabs`, where the chat goes",
		["taken"] = "how much of the app's window packages and the panel take",
		["room"] = "how wide the app's window grows for a chat's window, without those",
		["width"] = "how wide the app's window is now",
		["hidden"] = "draw no button",
	},
	styles = {
		[".window-places"] = { padding = 6, gap = 2 },
		[".window-place"] = { padding = { 4, 4, 4, 8 }, gap = 10 },
	},
	example = {
		id = "example",
		chat = "a",
		mod = "window-1",
		title = "Code",
		place = { panes = { { id = "page", title = "Website" } } },
		taken = 0,
		room = 1180,
	},

	init = function(previous: any, props: Props, restored: boolean)
		local kept: any = previous or {}
		-- At a launch no chat shows yet: the first to brings its windows forward too.
		local state: State = { chats = kept.chats or {}, mods = kept.mods or {}, asked = kept.asked or 0, shown = if restored then nil else kept.shown, turned = kept.turned or 0, open = false }
		if restored then
			-- The windows went with the app. Each chat's come back as it
			-- shows (`unplaced`).
			for _, views in state.chats do
				for _, view in views do
					view.away = if view.at == "window" then true else nil
				end
			end
		end
		return state, { placed(state) }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" or msg == "dismiss" then
			state.open = msg == "toggle" and not state.open
			return state, nil
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.changes and msg.chat == props.chat and props.chat and props.mod then
			state.asked += 1
			state.mods[props.chat] = props.mod
			local views = state.chats[props.chat] or {}
			state.chats[props.chat] = views
			local sends: { any } = {}
			local opened: { [string]: boolean } = {}
			for _, change in msg.changes do
				opened[change.key] = change.at == "window"
				local now = views[change.key]
				local view = find(props, change.key)
				if view and change.listed then
					if now then
						now.title, now.min, now.order = view.title, view.min, view.order
					end
					continue
				elseif view then
					views[change.key] = { at = change.at, title = view.title, where = view.where, fits = change.fits, min = view.min, order = view.order }
					if change.at == "window" then
						-- It comes by itself: the user goes on typing.
						table.insert(sends, open(state, props.chat, view, false))
					end
				else
					views[change.key] = nil
				end
				if now and now.at == "window" and not (view and change.at == "window") then
					table.insert(sends, close(state, props.chat, change.key))
				end
			end
			table.insert(sends, placed(state))
			for _, send in shown(state, props, on_screen(props), opened) do
				table.insert(sends, send)
			end
			return state, sends
		elseif msg.shown ~= nil then
			return state, shown(state, props, if msg.shown ~= "" then msg.shown else nil)
		elseif msg.place then
			return state, put(state, props, msg.place, msg.at, msg.quiet ~= true)
		elseif msg.closed then
			local views = state.chats[msg.chat]
			local view = views and views[msg.closed]
			if not view or view.at ~= "window" then
				-- Put elsewhere, which closed it.
				return state, nil
			end
			-- Back beside the chat, but for a pane there is no room for. One
			-- whose window was refused, as too many are open, shows anyway.
			view.at = if not msg.refused and string.sub(msg.closed, 1, 5) == "pane-" and not fits_now(state, props, msg.chat, msg.closed) then "hidden" else "beside"
			return state, { placed(state) }
		elseif msg.forget then
			local sends: { any } = {}
			for key, view in state.chats[msg.forget] or {} do
				if view.at == "window" then
					table.insert(sends, close(state, msg.forget, key))
				end
			end
			state.chats[msg.forget] = nil
			state.mods[msg.forget] = nil
			table.insert(sends, placed(state))
			return state, sends
		end
		return nil, nil
	end,

	build = function(props: Props, state: State, app: any)
		local changes = unplaced(state, props, app)
		-- A view can't send: this does, once for each time.
		local asks = changes and simple_once { id = `place-{state.asked}`, msg = { changes = changes, chat = props.chat } }
		local turns = on_screen(props) ~= state.shown and simple_once { id = `shown-{state.turned}`, msg = { shown = on_screen(props) or "" } }
		local now = (props.chat and state.chats[props.chat]) or {}
		local rows: { any } = {}
		local hidden = false
		for _, view in views_of(props) do
			local there = now[view.key]
			if there then
				hidden = hidden or there.at == "hidden"
				local options = {
					{ id = "beside", icon = if string.sub(view.key, 1, 4) == "tab-" then "panel-right" else "columns-2", tooltip = "Beside the chat", msg = { place = view.key, at = "beside" } },
					{ id = "window", icon = "picture-in-picture-2", tooltip = "In a window of its own", msg = { place = view.key, at = "window" } },
				}
				if string.sub(view.key, 1, 5) == "pane-" then
					table.insert(options, { id = "hidden", icon = "eye-off", tooltip = "Hidden", msg = { place = view.key, at = "hidden" } } :: any)
				end
				table.insert(rows, ui.row {
					key = view.key,
					class = "window-place",
					align = "center",
					ui.text { view.title, truncate = true },
					ui.spacer(),
					segmented { options = options, selected = there.at, small = true },
				})
			end
		end
		return ui.row {
			shrink = false,
			gap = "none",
			asks,
			turns,
			#rows > 0 and not props.hidden and ui.popover {
				open = state.open,
				dismiss = "dismiss",
				side = "bottom",
				align = "end",
				gap = 6,
				width = 300,
				keys = { escape = "dismiss" },
				content = ui.column { class = "window-places", table.unpack(rows) },
				icon_button {
					icon = "picture-in-picture-2",
					size = "small",
					tooltip = if state.open then nil elseif hidden then "Show what is hidden, or move it to a window" else "Move to a window of its own",
					-- Lit while something is out of sight.
					active = state.open or hidden,
					msg = "toggle",
				},
			},
		}
	end,
}
