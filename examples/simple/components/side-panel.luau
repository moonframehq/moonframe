-- The panel on the right, as tabs: one for each plugin of the `right` region,
-- then those the chat's agent opened. The agent lists its tabs in its window's
-- `tab.props.tabs` and draws each one when its `view` is mounted with
-- `props.tab` (components/simple-chat tells it how), so they are part of the
-- one file it may write. `+` opens an empty one, which the next the agent
-- adds takes the place of; the shell tells the agent it is there.

local icon_button = use "icon-button"
local menu = use "menu"
local tabs = use "tabs"

type Tab = { id: string, title: string }

type Props = {
	id: string?,
	-- The plugins' mods, and what each calls its tab, by mod.
	plugins: { string },
	titles: { [string]: string }?,
	-- The chat shown, once started, and whether it has an empty tab.
	chat: string?,
	blank: boolean?,
	-- The chat's window, and the tabs it lists.
	mod: string?,
	listed: any,
	hide: any,
}

-- What the panel keeps of one chat's tabs, or of `NEW` without one.
type Kept = {
	-- The tab last picked. Until then an agent's newest shows.
	front: string?,
	seen: { [string]: boolean },
	closed: { [string]: boolean },
}

type State = { chats: { [string]: Kept }, menu: boolean }

local NEW = ""
local BLANK = "blank"
-- Tabs on the strip; the others are in its menu.
local ROOM = 3
-- Tabs an agent may list.
local MOST = 8

local function kept(state: State, chat: string?): Kept
	local key = chat or NEW
	local found = state.chats[key]
	if not found then
		local fresh: Kept = { front = nil, seen = {}, closed = {} }
		state.chats[key] = fresh
		return fresh
	end
	return found
end

-- An agent's tabs, only those that are well formed.
local function listed(props: Props): { Tab }
	local out: { Tab } = {}
	local known: { [string]: boolean } = {}
	if not props.mod or type(props.listed) ~= "table" then
		return out
	end
	for _, tab in props.listed do
		local id = type(tab) == "table" and tab.id
		if type(id) == "string" and string.match(id, "^[%w%-]+$") and #id <= 32 and not known[id] and #out < MOST then
			known[id] = true
			table.insert(out, {
				id = `chat-{id}`,
				title = if type(tab.title) == "string" then tab.title else id,
			})
		end
	end
	return out
end

-- A plugin names its tab with its own `tab` entry; else it has its name.
local function plugins(props: Props): { Tab }
	local out: { Tab } = {}
	for _, name in props.plugins do
		local words = string.gsub(name, "[-_]", " ")
		local own = props.titles and props.titles[name]
		table.insert(out, { id = `plugin-{name}`, title = own or string.upper(string.sub(words, 1, 1)) .. string.sub(words, 2) })
	end
	return out
end

type Shown = { open: { Tab }, closed: { Tab }, front: string? }

-- The tabs to show and the one in front, from what a chat keeps.
local function shown(props: Props, keep: Kept): Shown
	local open, closed = plugins(props), {}
	local own = listed(props)
	-- The newest of the agent's, else the first plugin.
	local front = open[1] and open[1].id
	for _, tab in own do
		if keep.closed[tab.id] then
			table.insert(closed, tab)
		else
			table.insert(open, tab)
			front = tab.id
		end
	end
	if props.blank then
		table.insert(open, { id = BLANK, title = "New tab" })
		front = front or BLANK
	end
	for _, tab in open do
		if tab.id == keep.front then
			front = tab.id
		end
	end
	return { open = open, closed = closed, front = front }
end

-- Sent to the shell: the chat has an empty tab until one not `known` is listed.
local function blank(props: Props, open: boolean): { any }
	local known: { [string]: boolean } = {}
	for _, tab in if type(props.listed) == "table" then props.listed else {} do
		if type(tab) == "table" and type(tab.id) == "string" then
			known[tab.id] = true
		end
	end
	return { { to = "parent", msg = { blank = { chat = props.chat, known = if open then known else nil } } } }
end

local function hint(icon: any, title: string, about: string): Element
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		gap = "small",
		style = { padding = 24 },
		ui.icon { name = icon, tone = "muted" },
		ui.text { title, weight = "medium" },
		ui.text { about, size = "small", tone = "muted", wrap = true },
	}
end

return component {
	title = "Side Panel",
	category = "Simple",
	icon = "panel-right",
	description = "The panel on the right: a tab for each plugin and for each view the chat's agent opened, and + for an empty one it can fill.",
	when = "Simple's shell only.",
	props = {
		["plugins"] = "the mods of the `right` region",
		["titles"] = "what those call their tabs, by mod",
		["chat"] = "the chat shown, once started",
		["blank"] = "it has an empty tab, opened with +",
		["mod"] = "the chat's window, once written",
		["listed"] = "the tabs it lists: { id, title }",
		["hide"] = "sent to the shell by the button that hides the panel",
	},
	example = { id = "example", plugins = {} },

	init = function(previous: any): State
		local state = previous or {}
		state.chats = state.chats or {}
		state.menu = false
		return state
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local keep = kept(state, props.chat or props.mod)
		if msg == "hide" then
			return state, { { to = "parent", msg = props.hide } }
		elseif msg == "menu" then
			state.menu = not state.menu
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.select then
			-- The one left has been seen too, though never picked.
			local left = shown(props, keep).front
			if left then
				keep.seen[left] = true
			end
			keep.front, keep.closed[msg.select], keep.seen[msg.select] = msg.select, nil, true
			state.menu = false
		elseif msg.close == BLANK then
			return state, blank(props, false)
		elseif msg.close then
			keep.closed[msg.close] = true
		elseif msg.add and props.chat then
			keep.front = BLANK
			state.menu = false
			-- One at a time: another click brings it back to the front.
			return state, if props.blank then nil else blank(props, true)
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local keep: Kept = state.chats[props.chat or props.mod or NEW] or { front = nil, seen = {}, closed = {} } :: Kept
		local now = shown(props, keep)

		-- The first few, and always the one in front.
		local strip: { any }, more: { any } = {}, {}
		local at = 1
		for index, tab in now.open do
			if tab.id == now.front then
				at = index
			end
		end
		local first = math.max(at - ROOM, 0)
		for index, tab in now.open do
			local agents = string.sub(tab.id, 1, 7) ~= "plugin-"
			if index > first and index <= first + ROOM then
				table.insert(strip, {
					id = tab.id,
					label = tab.title,
					tooltip = tab.title,
					closable = agents and tab.id == now.front,
					status = if tab.id ~= BLANK and agents and keep.front and tab.id ~= now.front and not keep.seen[tab.id] then "done" else nil,
				})
			else
				table.insert(more, { id = tab.id, label = tab.title })
			end
		end
		if #now.closed > 0 then
			if #more > 0 then
				table.insert(more, "separator")
			end
			table.insert(more, { heading = "Closed" })
			for _, tab in now.closed do
				table.insert(more, { id = tab.id, label = tab.title })
			end
		end

		local body: any
		local front = now.front
		if front == BLANK then
			body = hint("layout-dashboard", "Empty tab", "Ask the agent to fill it with widgets.")
		elseif front and string.sub(front, 1, 7) == "plugin-" then
			body = ui.mount(string.sub(front, 8))
		elseif front then
			body = ui.mount { props.mod :: string, id = front, props = { tab = string.sub(front, 6) } }
		elseif props.chat then
			body = hint("panel-right", "No tabs yet", "Press + to open an empty one.")
		else
			body = hint("panel-right", "No tabs yet", "Start a chat, and its agent can show things here.")
		end

		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "simple-bar",
				drag = true,
				height = 40,
				shrink = false,
				align = "center",
				gap = "small",
				ui.row { grow = true, style = { clip = true }, tabs { tabs = strip, selected = front, variant = "compact", in_bar = true } },
				#more > 0 and ui.popover {
					open = state.menu,
					dismiss = "menu",
					side = "bottom",
					align = "end",
					width = 200,
					style = { padding = 0, radius = 10 },
					content = menu { items = more, event = "select" },
					icon_button { icon = "chevron-down", size = "small", tooltip = if state.menu then nil else "More tabs", msg = "menu" },
				},
				props.chat and icon_button {
					icon = "plus",
					size = "small",
					tooltip = "New tab",
					msg = { add = true },
				},
				icon_button { icon = "panel-right", size = "small", tooltip = "Hide the panel", msg = "hide" },
			},
			body,
		}
	end,
}
