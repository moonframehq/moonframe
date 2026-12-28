-- What plugins add to the header: an icon each for those the user pinned, and
-- one button with a menu of them all. A plugin's mod of the region `header`
-- draws only the inside of its panel, mounted here in a popover under its icon.
--
-- A mod says how it stands on `simple/header/<mod>`, all of it optional:
-- `{ dot = there is news, text = "2 to review", quiet = no icon for now,
-- close = a number, that closes its panel as it changes }`, and hears on
-- `simple/header-open` the mod whose panel shows, or false.

local icon_button = use "icon-button"

type Size = { width: number, height: number }

type Props = {
	id: string?,
	mods: { string },
	kinds: { any }?,
	pinned: { [string]: boolean }?,
}

type Status = { dot: boolean, quiet: boolean, text: string?, close: number? }

type State = {
	-- Pinned and unpinned by the user, over `props.pinned`.
	pins: { [string]: boolean },
	menu: boolean,
	-- The mod whose panel shows.
	open: string?,
	status: { [string]: Status },
}

type Plugin = { name: string, title: string, icon: string, width: number, room: Size, pinned: boolean, status: Status }

local TOPIC = "simple/header/"
-- The most icons beside the menu's button; the others are in it.
local MOST = 4
local TEXT = 24
local MENU: Size = { width = 680, height = 480 }
local QUIET: Status = { dot = false, quiet = false }

local function between(value: any, low: number, high: number, default: number): number
	return if type(value) == "number" and value == value then math.clamp(value, low, high) else default
end

-- The mods with their icons, in the order of the region.
local function plugins(props: Props, state: State): { Plugin }
	local kinds: { [string]: any } = {}
	for _, kind in props.kinds or {} do
		kinds[kind.kind] = kind
	end
	local list: { Plugin } = {}
	for _, name in props.mods do
		local kind = kinds[`mod:{name}`] or {}
		local own = if type(kind.props) == "table" then kind.props else {}
		local room = if type(own.room) == "table" then own.room else {}
		local pinned = state.pins[name]
		if pinned == nil then
			pinned = props.pinned ~= nil and props.pinned[name] == true
		end
		table.insert(list, {
			name = name,
			title = kind.title or name,
			icon = kind.icon or "package",
			width = between(own.width, 200, 480, 320),
			room = { width = between(room.width, 400, 1000, MENU.width), height = between(room.height, 300, 900, MENU.height) },
			pinned = pinned,
			status = state.status[name] or QUIET,
		})
	end
	return list
end

-- Shows the menu, a mod's panel, or neither, and says what that changes.
local function show(state: State, props: Props, menu: boolean, open: Plugin?): { any }
	local was, before = state.menu or state.open ~= nil, state.open
	state.menu, state.open = menu, open and open.name
	local now = menu or open ~= nil
	local sends: { any } = {}
	if state.open ~= before then
		table.insert(sends, { to = "topic:simple/header-open", msg = state.open or false })
	end
	if now then
		table.insert(sends, { to = "app:grow", msg = if open then open.room else MENU })
	end
	if now ~= was then
		table.insert(sends, { to = "parent", msg = if now then "tools-open" else "tools-closed" })
	end
	return sends
end

local function find(props: Props, state: State, name: any): Plugin?
	for _, plugin in plugins(props, state) do
		if plugin.name == name then
			return plugin
		end
	end
	return nil
end

-- Takes no place until `shown`, then pops in. Each keyed, and its seat drawn
-- before it, so that the first time animates.
local function seat(name: string, shown: boolean, dot: boolean, button: Element?): Element
	return ui.row {
		key = name,
		gap = "none",
		shrink = false,
		float = if shown then nil else "top-right",
		ui.row { key = "seat", width = 0, shrink = false },
		shown and ui.row { key = "button", class = "bar-pop", gap = "none", shrink = false, button },
		ui.row {
			key = "news",
			width = 8,
			height = 8,
			align = "center",
			justify = "center",
			float = { top = 2, right = 2 },
			ui.row { class = "header-plugins-dot", state = if shown and dot then "new" else "none" },
		},
	}
end

local function panel(plugin: Plugin, button: Element): Element
	return ui.popover {
		open = true,
		dismiss = "close",
		side = "bottom",
		align = "end",
		gap = 6,
		width = plugin.width,
		content = ui.column { gap = "none", ui.mount(plugin.name) },
		button,
	}
end

local function row(plugin: Plugin): Element
	return ui.row {
		key = plugin.name,
		class = "menu-item",
		align = "center",
		shrink = false,
		msg = { open = plugin.name },
		ui.icon { name = plugin.icon :: any, class = "menu-icon" },
		ui.text { plugin.title, truncate = true },
		ui.spacer(),
		plugin.status.text and ui.text { plugin.status.text, size = "small", tone = if plugin.status.dot then "accent" else "muted" },
		icon_button {
			icon = "pin",
			size = "small",
			tone = if plugin.pinned then "accent" else nil,
			tooltip = if plugin.pinned then `Take {plugin.title} out of the header` else `Keep {plugin.title} in the header`,
			msg = { pin = plugin.name, on = not plugin.pinned },
		},
	}
end

local function menu(list: { Plugin }, manage: boolean, button: Element): Element
	local rows: { any } = {}
	for _, plugin in list do
		table.insert(rows, row(plugin))
	end
	return ui.popover {
		class = "dropdown-popover",
		open = true,
		dismiss = "close",
		side = "bottom",
		align = "end",
		gap = 6,
		width = 290,
		content = ui.column {
			gap = "none",
			style = { padding = 4 },
			ui.row { class = "menu-heading", ui.text "Plugins" },
			ui.column { gap = "none", scroll = true, max_height = 320, shrink = false, table.unpack(rows) },
			manage and ui.column { class = "menu-separator", ui.divider() },
			manage and ui.row {
				class = "menu-item",
				align = "center",
				msg = "manage",
				ui.icon { name = "settings", class = "menu-icon" },
				ui.text "Manage Plugins…",
			},
		},
		button,
	}
end

return component {
	title = "Header Plugins",
	category = "Simple",
	icon = "layout-grid",
	description = "The icons plugins add to the header, those the user pinned, and the menu with all of them.",
	when = "Simple's shell only: it hears `tools-open` as a panel or the menu opens, and `tools-closed`.",
	props = {
		["mods"] = "the mods of the region `header`; nothing shows without one",
		["kinds"] = "`app.kinds`, with the title, the icon and the size of each",
		["pinned"] = "the mods with an icon from the start, until the user unpins them",
	},
	styles = {
		-- Its delay is for a new icon: the dot follows it.
		[".header-plugins-dot"] = { width = 8, height = 8, radius = 5, background = "accent", transition = "240ms cubic-bezier(0.3, 1.6, 0.6, 1) 260ms" },
		[".header-plugins-dot:none"] = { width = 0, height = 0, transition = "160ms ease-in" },
	},
	example = { id = "example", mods = { "memories" }, kinds = { { kind = "mod:memories", title = "Memories", icon = "brain" } }, pinned = { memories = true } },

	subscribe = { "simple/header/*" },

	init = function(previous: any): any
		local state: State = { pins = (previous and previous.pins) or {}, menu = false, open = nil, status = {} }
		-- The app may have been quit with a panel open, and topics are kept.
		return state, { { to = "topic:simple/header-open", msg = false } }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "close" then
			return state, show(state, props, false, nil)
		elseif msg == "menu" then
			return state, show(state, props, not state.menu, nil)
		elseif msg == "manage" then
			local sends = show(state, props, false, nil)
			table.insert(sends, { to = "app:command", msg = "show-plugins" })
			return state, sends
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.open then
			local plugin = find(props, state, msg.open)
			return state, show(state, props, false, if state.open == msg.open then nil else plugin)
		elseif msg.show then
			-- Asked for by the plugin itself (components/plugin-show).
			return state, show(state, props, false, find(props, state, msg.show))
		elseif msg.pin then
			state.pins[msg.pin] = msg.on == true
			return state, nil
		elseif type(msg.topic) == "string" and string.sub(msg.topic, 1, #TOPIC) == TOPIC then
			local name = string.sub(msg.topic, #TOPIC + 1)
			local value = if type(msg.value) == "table" then msg.value else {}
			local before = state.status[name]
			state.status[name] = {
				dot = value.dot == true,
				quiet = value.quiet == true,
				text = if type(value.text) == "string" and utf8.len(value.text) ~= nil then string.sub(value.text, 1, (utf8.offset(value.text, TEXT + 1) or #value.text + 1) - 1) else nil,
				close = if type(value.close) == "number" then value.close else nil,
			}
			if state.open == name and before and before.close ~= state.status[name].close then
				return state, show(state, props, false, nil)
			end
			return state, nil
		end
		return nil, nil
	end,

	-- The bar gives way to an app's: nothing of it shows then.
	leave = function(state: State, props: Props): { any }
		return show(state, props, false, nil)
	end,

	build = function(props: Props, state: State, app: any): any
		local list = plugins(props, state)
		if #list == 0 then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		local icons: { any } = {}
		local held: Plugin? = nil
		local news, drawn = false, 0
		for _, plugin in list do
			local open = state.open == plugin.name
			local pinned = plugin.pinned and drawn < MOST
			if pinned then
				local shown = open or not plugin.status.quiet
				if shown then
					drawn += 1
				end
				local button = icon_button { icon = plugin.icon, size = "small", tooltip = if plugin.status.text then `{plugin.title}, {plugin.status.text}` else plugin.title, active = open, msg = { open = plugin.name } }
				table.insert(icons, seat(plugin.name, shown, plugin.status.dot and not open, if open then panel(plugin, button) else button))
			else
				held = if open then plugin else held
				news = news or (plugin.status.dot and not open)
			end
		end
		local button = icon_button { icon = "layout-grid", size = "small", tooltip = "Plugins", active = state.menu or held ~= nil, msg = "menu" }
		if state.menu then
			-- A sealed app keeps the plugins it was built with.
			local sealed = app ~= nil and app.capabilities ~= nil and app.capabilities.sealed == true
			button = menu(list, not sealed, button)
		elseif held then
			button = panel(held, button)
		end
		table.insert(icons, seat("menu", true, news, button))
		return ui.row { gap = "small", align = "center", shrink = false, table.unpack(icons) }
	end,
}
