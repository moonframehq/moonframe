-- The saved UIs, as cards with their pictures: a place of the Apps
-- page. A click opens one beside a new chat; its menu starts a chat on a copy,
-- makes it what Simple opens with, installs it as an app of its own, exports
-- it as a Mac app, shares it, copies a link, renames or deletes it.

local context_menu = use "context-menu"
local export_app = use "export-app"
local install_app = use "install-app"
local share_ui = use "share-ui"
local start_picker = use "start-picker"
local ui_sketch = use "ui-sketch"

type Props = { start: string, kinds: { any }?, width: number?, narrow: boolean?, mac: boolean? }

type State = {
	list: { any }?,
	query: string,
	-- The search field takes the keyboard as this turns true.
	focus: boolean,
	-- The card whose menu is open, and the one being renamed.
	menu: string?,
	sharing: { id: string, name: string, updated: string, missing_board: boolean? }?,
	naming: string?,
	-- Those installed as apps, by id; nil where the system can have none.
	installed: { [string]: any }?,
	-- The one whose sheet to install it is open.
	installing: { id: string, name: string, icon: string? }?,
	-- The one whose sheet to export it is open.
	exporting: { id: string, name: string, updated: string, icon: string? }?,
	name: string,
	-- "When Simple opens" is open.
	choosing: boolean,
	problem: string?,
}

-- A card and what is between two, and the edges of them all, in pixels.
local CARD = { width = 204, height = 198, gap = 12, edge = 10 }

local LIST = { to = "provider:chat", msg = { list_ui = true } }

local INSTALLED = { to = "app:launcher", msg = { list = true, reply = { launchers = true } } }

-- The symbol its window has in the activity bar.
local function symbol(props: Props, id: string): string?
	local icon = nil
	for _, kind in props.kinds or {} do
		icon = if kind.kind == `mod:{id}` then kind.icon else icon
	end
	return icon
end

local function card(props: Props, state: State, saved: any, exports: boolean): Element
	local installed = state.installed and state.installed[saved.id]
	local items: { any } = {
		{ id = "seed", label = "Use in a New Chat", icon = "square-pen" },
		{ id = "start", label = if props.start == saved.id then "Use Default Home" else "Make This My Home", icon = "house" },
	}
	if state.installed then
		table.insert(items, { id = "install", label = if installed then "Change App…" else "Install as App…", icon = "app-window" })
	end
	if installed then
		table.insert(items, { id = "uninstall", label = "Uninstall App", icon = "circle-x" })
	end
	for _, item in {
		"separator",
		{ id = "rename", label = "Rename…", icon = "pencil" },
		{ id = "share", label = "Share…", icon = "share" },
		exports and { id = "export", label = "Export Mac App…", icon = "package" } or false,
		-- components/simple-links opens it.
		{ id = "link", label = "Copy Link", icon = "link", copy = `simple://saved/{saved.id}` },
		{ id = "delete", label = "Delete", icon = "trash-2", danger = true },
	} :: { any } do
		if item then
			table.insert(items, item)
		end
	end
	local menu: any = {
		open = state.menu == saved.id,
		context = { menu = saved.id },
		dismiss = "close",
		event = "act",
		width = 220,
		items = items,
		ui.column {
			key = `saved-{saved.id}`,
			class = "saved-ui",
			width = CARD.width,
			shrink = false,
			msg = if state.naming == saved.id then nil else { open = saved.id },
			ui_sketch { sketch = saved.sketch, width = 192, height = 134, icon = symbol(props, saved.id) },
			if state.naming == saved.id
				then ui.input { id = `name-{saved.id}`, class = "saved-ui-name", focus = true, value = state.name, change = "name", submit = "rename", blur = "rename", keys = { escape = "close" } }
				else ui.row {
					gap = "small",
					align = "center",
					shrink = false,
					ui.text { saved.name, weight = "medium", truncate = true },
					ui.spacer(),
					installed and ui.icon { name = "app-window", size = "small", tone = "muted", tooltip = `Installed as {installed.name}` },
					props.start == saved.id and ui.icon { name = "house", size = "small", tone = "accent" },
					ui.button { icon = "ellipsis", small = true, variant = "ghost", msg = { menu = saved.id } },
				},
			saved.from and ui.text { `From {saved.from}`, size = "small", tone = "muted", truncate = true },
		},
	}
	return context_menu(menu)
end

return component {
	title = "Saved UIs",
	category = "Simple",
	icon = "bookmark",
	description = "The UIs saved from chats, as cards with their pictures, and which one Simple opens with.",
	when = "Simple's `apps-page` only: it hears `{ open_ui = id }`, `{ seed = id }`, `{ start_with = id }`, `{ ask = { delete_ui = id } }`, `back` and `escape`.",
	props = {
		["start"] = "what Simple opens with: `last`, `new`, `home` or a saved UI's id",
		["width"] = "what they have to fill, for how many are on a line",
		["kinds"] = "the shell's `app.kinds`, for the icon of one with no picture",
		["narrow"] = "no room for the places beside them: what Simple opens with goes under the search",
		["mac"] = "name the search's shortcut as a Mac does",
	},
	styles = {
		[".saved-uis"] = { padding = { CARD.gap, CARD.edge, 0, CARD.edge }, gap = CARD.gap },
		[".saved-uis-start"] = { padding = { 0, 16, 8, 16 } },
		[".saved-uis-search"] = { padding = { 6, 16, 8, 16 } },
		[".saved-ui"] = { padding = 6, gap = 5, radius = 10 },
		[".saved-ui:hover"] = { background = "list-hover" },
		[".saved-ui-name"] = { background = "background", border = true, border_color = "border", radius = 6, padding = { 3, 6 } },
	},
	example = { id = "example", start = "last" },

	-- Read again each time it shows: another window may have saved one.
	init = function(_: any)
		return { query = "", focus = true, name = "", choosing = false }, { LIST, INSTALLED }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		state.problem = nil
		-- A field names its message beside what is typed.
		local kind = if type(msg) == "table" then msg.msg else msg
		if kind == "dismiss-share" then
			state.sharing = nil
		elseif kind == "install-close" then
			state.installing = nil
		elseif kind == "export-close" then
			state.exporting = nil
		elseif msg == "exported" then
			return state, { LIST }
		elseif kind == "close" then
			state.menu = nil
			state.naming = nil
			state.choosing = false
		elseif msg == "choose" then
			state.choosing = not state.choosing
		elseif msg == "find" then
			state.focus = true
		elseif msg == "back" then
			return state, { { to = "parent", msg = "back" } }
		elseif kind == "escape" then
			if state.query == "" then
				return state, { { to = "parent", msg = "escape" } }
			end
			state.query = ""
		elseif kind == "left" then
			state.focus = false
		elseif kind == "rename" then
			local id = state.naming
			state.naming = nil
			if id and string.match(state.name, "%S") then
				return state, { { to = "provider:chat", msg = { rename_ui = id, name = state.name } } }
			end
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "query" then
			state.query = msg.value or ""
		elseif msg.msg == "name" then
			state.name = msg.value or ""
		elseif msg.menu then
			state.menu = if state.menu == msg.menu then nil else msg.menu
		elseif msg.open then
			return state, { { to = "parent", msg = { open_ui = msg.open } } }
		elseif msg.starts then
			state.choosing = false
			return state, { { to = "parent", msg = { start_with = msg.starts } } }
		elseif msg.act then
			local id = state.menu
			state.menu = nil
			if not id then
				return state, nil
			elseif msg.act == "seed" then
				return state, { { to = "parent", msg = { seed = id } } }
			elseif msg.act == "start" then
				return state, { { to = "parent", msg = { start_with = if props.start == id then "home" else id } } }
			elseif msg.act == "delete" then
				return state, { { to = "parent", msg = { ask = { delete_ui = id } } } }
			elseif msg.act == "uninstall" then
				return state, { { to = "app:launcher", msg = { remove = id, reply = { uninstalled = true } } } }
			elseif msg.act == "rename" or msg.act == "share" or msg.act == "install" or msg.act == "export" then
				for _, saved in state.list or {} do
					if saved.id == id then
						if msg.act == "install" then
							state.installing = { id = id, name = saved.name, icon = symbol(props, id) }
						elseif msg.act == "export" then
							state.exporting = { id = id, name = saved.name, updated = saved.updated, icon = symbol(props, id) }
						elseif msg.act == "share" then
							state.sharing = { id = id, name = saved.name, updated = saved.updated, missing_board = saved.missing_board }
						else
							state.naming, state.name = id, saved.name
						end
						break
					end
				end
			end
		elseif msg.launchers then
			if msg.ok then
				local installed: { [string]: any } = {}
				for _, one in msg.list or {} do
					installed[one.mod] = one
				end
				state.installed = installed
			end
		elseif msg.install_done or msg.uninstalled then
			state.installing = nil
			state.problem = if msg.uninstalled and not msg.ok then msg.error else nil
			return state, { INSTALLED }
		elseif msg.action == "list_ui" then
			state.list = msg.list or {}
		elseif msg.action then
			state.problem = if msg.ok then nil else msg.error
			return state, { LIST, INSTALLED }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State, app: any)
		local sharing, installing, exporting = state.sharing, state.installing, state.exporting
		-- Only where this Simple came with a player to put in them.
		local exports = app ~= nil and app.chat ~= nil and app.chat.mac_apps ~= nil
		local found: { any } = {}
		local query = string.lower(state.query)
		for _, saved in state.list or {} do
			if query == "" or string.find(string.lower(`{saved.name} {saved.from or ""}`), query, 1, true) then
				table.insert(found, saved)
			end
		end
		local none = #found == 0 and state.list ~= nil
		local across = math.max(1, math.floor(((props.width or 680) - 2 * CARD.edge + CARD.gap) / (CARD.width + CARD.gap)))
		-- Only the lines that show are drawn: each card has a picture.
		local function row(index: number): Element
			local cards: { any } = {}
			for at = (index - 1) * across + 1, math.min(index * across, #found) do
				table.insert(cards, card(props, state, found[at], exports))
			end
			return ui.row { class = "saved-uis", align = "start", table.unpack(cards) }
		end
		local starts = ui.row {
			shrink = false,
			align = "center",
			gap = "small",
			ui.text { "When Simple opens", size = "small", tone = "muted" },
			start_picker { start = props.start, saved = state.list, open = state.choosing, width = 180 },
		}
		return ui.column {
			grow = true,
			gap = "none",
			-- As the search of the chats, whose place it takes.
			ui.row {
				class = "saved-uis-search",
				shrink = false,
				align = "center",
				gap = "small",
				ui.button { "Apps", icon = "arrow-left", variant = "ghost", msg = "back" },
				ui.row {
					class = "history-search",
					state = if state.query ~= "" then "searching" else nil,
					grow = true,
					height = 34,
					align = "center",
					ui.icon { name = "search", size = "small", tone = "muted" },
					ui.input {
						id = "saved",
						class = "history-field",
						grow = true,
						focus = state.focus and state.naming == nil and not sharing and not installing and not exporting,
						blur = "left",
						value = state.query,
						placeholder = "Search saved UIs",
						change = "query",
						keys = { escape = "escape" },
					},
					ui.text { if state.query ~= "" then "esc" elseif props.mac then "⌘F" else "Ctrl F", size = "small", tone = "muted" },
				},
				not props.narrow and starts,
			},
			props.narrow and ui.row { class = "saved-uis-start", shrink = false, starts },
			state.problem and ui.text { state.problem, class = "saved-uis-start", size = "small", tone = "danger", wrap = true },
			if none
				then ui.column {
					grow = true,
					align = "center",
					gap = "small",
					style = { padding = { 60, 40 } },
					ui.text { if query == "" then "No saved UIs yet" else "No saved UI matches", tone = "muted" },
					query == "" and ui.text { "Click a chat's title, then Save This UI, to keep its window here.", size = "small", tone = "muted" },
				}
				else ui.list { id = "saved-uis", grow = true, count = math.ceil(#found / across), row_height = CARD.height + CARD.gap, row = row },
			installing and install_app {
				id = `install-{installing.id}`,
				mod = installing.id,
				name = installing.name,
				icon = installing.icon,
				installed = state.installed and state.installed[installing.id],
			},
			exporting and export_app { id = `export-{exporting.id}`, saved = exporting.id, name = exporting.name, updated = exporting.updated, icon = exporting.icon },
			sharing and share_ui { id = sharing.id, saved = sharing.id, name = sharing.name, updated = sharing.updated, missing_board = sharing.missing_board, mac = props.mac },
		}
	end,
}
