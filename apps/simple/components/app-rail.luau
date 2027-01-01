-- Simple's activity bar: the chats, the Apps page, the apps the user keeps, a line, and what
-- chats just made (components/simple-apps). A click sends the shell
-- `{ activity = id }` (false for the chats); a right click offers to keep an
-- app, take it off, or open the chat that made it, as `{ keep = id }`,
-- `{ drop = id }` and `{ app_chat = chat }`.

local context_menu = use "context-menu"

type Props = {
	id: string?,
	apps: any,
	-- The app shown; nil while the chats are.
	selected: string?,
	-- The Apps page shows (components/apps-page).
	page: boolean?,
	-- Those opened once, so the others get a dot.
	seen: { [string]: boolean },
}

type State = { menu: string? }

local WIDTH = 48
-- The tile of the Apps page: no mod has such a name.
local PAGE = ":apps"

local function tile(props: Props, id: string?, icon: string, title: string, dot: boolean): Element
	return ui.column {
		key = if id == PAGE then "apps-page" else `app-{id or "chats"}`,
		class = "app-tile",
		selected = id == (if props.page then PAGE else props.selected),
		width = 36,
		height = 36,
		shrink = false,
		gap = "none",
		align = "center",
		tooltip = title,
		asks = false,
		msg = { pick = id or false },
		ui.row { width = 36, height = 9, justify = "end", dot and ui.row { class = "app-dot", width = 7, height = 7 } },
		ui.icon { name = icon :: any },
	}
end

-- The chats' tile. Its menu brings back the plugins' apps taken off.
local function chats_tile(props: Props, state: State): Element
	local own = tile(props, nil, "message-circle", "Chats", false)
	local removed: { any } = props.apps.removed or {}
	if #removed == 0 then
		return own
	end
	local items: { any } = {}
	for _, found in removed do
		table.insert(items, { id = `back-{found.id}`, label = `Add {found.title} Back`, icon = "plus" })
	end
	return context_menu {
		open = state.menu == "",
		context = { menu = "" },
		dismiss = "close",
		event = "act",
		width = 250,
		side = "right",
		items = items,
		own,
	}
end

local function app_tile(props: Props, state: State, found: any): Element
	local items: { any } = {
		if found.kept
			then { id = "drop", label = "Remove from Activity Bar", icon = "x" }
			else { id = "keep", label = "Keep in Activity Bar", icon = "plus" },
	}
	if found.chat then
		table.insert(items, { id = "chat", label = "Open Its Chat", icon = "message-circle" })
	end
	if not found.kept then
		table.insert(items, { id = "drop", label = "Close", icon = "x" })
	end
	return context_menu {
		open = state.menu == found.id,
		context = { menu = found.id },
		dismiss = "close",
		event = "act",
		width = 230,
		side = "right",
		items = items,
		tile(props, found.id, found.icon, found.title, found.dot == true or (not found.kept and not props.seen[found.id])),
	}
end

return component {
	title = "App Rail",
	category = "Simple",
	icon = "panel-left",
	description = "Simple's activity bar: chats, the Apps page, kept apps, and those just made under a line.",
	when = "Simple's shell only.",
	props = {
		["apps"] = "what `simple-apps` returned",
		["selected"] = "the app shown, nil for the chats",
		["page"] = "the Apps page shows",
		["seen"] = "the apps opened once, by id",
	},
	styles = {
		[".app-rail"] = { padding = { 0, 6, 8, 6 }, gap = 6 },
		[".app-tile"] = { radius = 8, color = "muted-foreground" },
		[".app-tile:hover"] = { background = "list-hover", color = "foreground" },
		[".app-tile:selected"] = { background = "accent/15", color = "accent" },
		[".app-dot"] = { background = "accent", radius = 999 },
		[".app-line"] = { background = "border" },
		[".app-list"] = { gap = 6 },
	},
	example = { id = "example", apps = { kept = {}, recent = {}, all = {} }, seen = {} },

	init = function(_: any)
		return {}
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "close" then
			state.menu = nil
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.menu then
			state.menu = msg.menu
		elseif msg.pick ~= nil then
			state.menu = nil
			return state, { { to = "parent", msg = if msg.pick == PAGE then "apps" else { activity = msg.pick } } }
		elseif msg.act and state.menu then
			local id = state.menu
			state.menu = nil
			local back = string.match(msg.act, "^back%-(.+)$")
			if back then
				return state, { { to = "parent", msg = { keep = back } } }
			elseif msg.act == "chat" then
				local found = props.apps.all[id]
				return state, if found and found.chat then { { to = "parent", msg = { app_chat = found.chat } } } else nil
			end
			return state, { { to = "parent", msg = { [msg.act] = id } } }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local column = {
			class = "app-rail",
			width = WIDTH,
			shrink = false,
			align = "center",
			chats_tile(props, state),
			tile(props, PAGE, "blocks", "Apps", false),
		} :: { [any]: any }
		-- The apps scroll under the chats, however many are kept.
		local apps: { [any]: any } = { class = "app-list", grow = true, scroll = true, align = "center", width = WIDTH }
		for _, found in props.apps.kept do
			table.insert(apps, app_tile(props, state, found))
		end
		if #props.apps.recent > 0 then
			table.insert(apps, ui.row { class = "app-line", width = 24, height = 1, shrink = false })
		end
		for _, found in props.apps.recent do
			table.insert(apps, app_tile(props, state, found))
		end
		table.insert(column, ui.column(apps))
		return ui.column(column)
	end,
}
