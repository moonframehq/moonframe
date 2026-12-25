-- The saved UIs, as cards with their pictures: the second tab of Earlier
-- Chats. A click opens one beside a new chat; its menu starts a chat on a copy,
-- makes it what Simple opens with, copies a simple:// link to it, renames or
-- deletes it.

local context_menu = use "context-menu"
local dropdown = use "dropdown"
local ui_sketch = use "ui-sketch"

type Props = { start: string, kinds: { any }?, width: number? }

type State = {
	list: { any }?,
	query: string,
	-- The card whose menu is open, and the one being renamed.
	menu: string?,
	naming: string?,
	name: string,
	-- "When Simple opens" is open.
	choosing: boolean,
	problem: string?,
}

-- A card and what is between two, and the edges of them all, in pixels.
local CARD = { width = 204, height = 198, gap = 12, edge = 14 }

local LIST = { to = "provider:chat", msg = { list_ui = true } }

local function card(props: Props, state: State, saved: any): Element
	local icon = nil
	for _, kind in props.kinds or {} do
		icon = if kind.kind == `mod:{saved.id}` then kind.icon else icon
	end
	local menu: any = {
		open = state.menu == saved.id,
		context = { menu = saved.id },
		dismiss = "close",
		event = "act",
		width = 220,
		items = {
			{ id = "seed", label = "Use in a New Chat", icon = "square-pen" },
			{ id = "start", label = if props.start == saved.id then "Don't Start Simple with This" else "Start Simple with This", icon = "house" },
			"separator",
			{ id = "rename", label = "Rename…", icon = "pencil" },
			-- components/simple-links opens it.
			{ id = "link", label = "Copy Link", icon = "link", copy = `simple://saved/{saved.id}` },
			{ id = "delete", label = "Delete", icon = "trash-2", danger = true },
		},
		ui.column {
			key = `saved-{saved.id}`,
			class = "saved-ui",
			width = CARD.width,
			shrink = false,
			msg = if state.naming == saved.id then nil else { open = saved.id },
			ui_sketch { sketch = saved.sketch, width = 192, height = 134, icon = icon },
			if state.naming == saved.id
				then ui.input { id = `name-{saved.id}`, class = "saved-ui-name", focus = true, value = state.name, change = "name", submit = "rename", blur = "rename", keys = { escape = "close" } }
				else ui.row {
					gap = "small",
					align = "center",
					shrink = false,
					ui.text { saved.name, weight = "medium", truncate = true },
					ui.spacer(),
					props.start == saved.id and ui.icon { name = "house", size = "small", tone = "accent" },
					ui.button { icon = "ellipsis", small = true, variant = "ghost", msg = { menu = saved.id } },
				},
			saved.from and ui.text { `From {saved.from}`, size = "small", tone = "muted", truncate = true },
		},
	}
	return context_menu(menu)
end

-- What Simple opens with: any of the saved ones, or none.
local function starts(props: Props, state: State): Element
	local options: { any } = {
		{ id = "last", label = "Where I left off" },
		{ id = "new", label = "A new chat" },
	}
	local value = "Where I left off"
	if props.start == "new" then
		value = "A new chat"
	end
	if state.list and #state.list > 0 then
		table.insert(options, "separator")
		table.insert(options, { heading = "A saved UI" })
		for _, saved in state.list do
			table.insert(options, { id = saved.id, label = saved.name, icon = "bookmark" })
			if saved.id == props.start then
				value = saved.name
			end
		end
	end
	return ui.row {
		class = "saved-uis-start",
		shrink = false,
		align = "center",
		gap = "small",
		ui.text { "When Simple opens", size = "small", tone = "muted" },
		dropdown { open = state.choosing, value = value, selected = props.start, options = options, toggle = "choose", dismiss = "close", event = "starts", width = 230, max_height = 280 },
	}
end

return component {
	title = "Saved UIs",
	category = "Simple",
	icon = "bookmark",
	description = "The UIs saved from chats, as cards with their pictures, and which one Simple opens with.",
	when = "Simple's shell only: it hears `{ open_ui = id }`, `{ seed = id }` and `{ start_with = id }`.",
	props = {
		["start"] = "what Simple opens with: `last`, `new` or a saved UI's id",
		["width"] = "what they have to fill, for how many are on a line",
		["kinds"] = "the shell's `app.kinds`, for the icon of one with no picture",
	},
	styles = {
		[".saved-uis"] = { padding = { CARD.gap, CARD.edge, 0, CARD.edge }, gap = CARD.gap },
		[".saved-uis-start"] = { padding = { 10, 20, 0, 20 } },
		[".saved-uis-search"] = { padding = { 8, 16, 16, 16 } },
		[".saved-ui"] = { padding = 6, gap = 5, radius = 10 },
		[".saved-ui:hover"] = { background = "list-hover" },
		[".saved-ui-name"] = { background = "background", border = true, border_color = "border", radius = 6, padding = { 3, 6 } },
	},
	example = { id = "example", start = "last" },

	-- Read again each time it shows: another window may have saved one.
	init = function(_: any)
		return { query = "", name = "", choosing = false }, { LIST }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		state.problem = nil
		if msg == "close" then
			state.menu = nil
			state.naming = nil
			state.choosing = false
		elseif msg == "choose" then
			state.choosing = not state.choosing
		elseif msg == "rename" or (type(msg) == "table" and msg.msg == "rename") then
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
				return state, { { to = "parent", msg = { start_with = if props.start == id then "last" else id } } }
			elseif msg.act == "delete" then
				return state, { { to = "provider:chat", msg = { delete_ui = id } } }
			elseif msg.act == "rename" then
				state.naming = id
				for _, saved in state.list or {} do
					if saved.id == id then
						state.name = saved.name
					end
				end
			end
		elseif msg.action == "list_ui" then
			state.list = msg.list or {}
		elseif msg.action then
			state.problem = if msg.ok then nil else msg.error
			return state, { LIST }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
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
				table.insert(cards, card(props, state, found[at]))
			end
			return ui.row { class = "saved-uis", align = "start", table.unpack(cards) }
		end
		return ui.column {
			grow = true,
			gap = "none",
			starts(props, state),
			state.problem and ui.text { state.problem, class = "saved-uis-start", size = "small", tone = "danger", wrap = true },
			if none
				then ui.column {
					grow = true,
					align = "center",
					gap = "small",
					style = { padding = { 60, 40 } },
					ui.text { if query == "" then "No saved UIs yet" else "No saved UI matches", tone = "muted" },
					query == "" and ui.text { "The bookmark over a chat's window saves it here.", size = "small", tone = "muted" },
				}
				else ui.list { id = "saved-uis", grow = true, count = math.ceil(#found / across), row_height = CARD.height + CARD.gap, row = row },
			ui.row {
				class = "saved-uis-search",
				shrink = false,
				ui.input { id = "saved", class = "past-search", grow = true, focus = state.naming == nil, value = state.query, placeholder = "Search saved UIs", change = "query" },
			},
		}
	end,
}
