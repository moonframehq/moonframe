-- The panel on the right, as tabs: one for each plugin of the `right` region,
-- then those the chat's agent opened. The agent lists its tabs in its window's
-- `tab.props.tabs` and draws each one when its `view` is mounted with
-- `props.tab` (components/simple-chat tells it how), so they are part of the
-- one file it may write. `+` opens an empty one, which the next the agent
-- adds takes the place of; the shell tells the agent it is there. The user
-- drags tabs into the order they want.

local icon_button = use "icon-button"
local menu = use "menu"
local progress_board = use "progress-board"
local subagents_panel = use "subagents-panel"
local tabs = use "tabs"

type Tab = { id: string, title: string }

type Props = {
	progress: any?,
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
	-- Where each of the chat's views shows (components/window-places).
	views: { { id: string, title: string, at: string } }?,
	-- The chat has had sub-agents, which have a tab: what of them was last
	-- asked for, which brings it to the front.
	agents: { n: number, job: string?, pick: (string | boolean)? }?,
	-- The plugin whose tab was last asked for, which brings it to the front.
	wanted: { n: number, mod: string }?,
	-- The panel's width, which it keeps as it slides.
	width: number?,
}

-- What the panel keeps of one chat's tabs, or of `NEW` without one.
type Kept = {
	-- The tab last picked. Until then an agent's newest shows.
	front: string?,
	seen: { [string]: boolean },
	closed: { [string]: boolean },
	-- As the user dragged them; none until then.
	order: { string }?,
	-- The plugin that showed, unpicked, as they were dragged: it stays, rather
	-- than whichever is first now.
	stays: string?,
	-- The last `agents.n` after which a tab was picked, or the tab closed.
	heard: number?,
	-- The last `wanted.n` after which a tab was picked.
	sought: number?,
}

type State = {
	chats: { [string]: Kept },
	menu: boolean,
	-- The plugins' tabs as the user dragged them, for every chat.
	plugins: { string },
	-- Where the tab being dragged would land: beside this one.
	over: { id: string, after: boolean, last: boolean }?,
}

local NEW = ""
local BLANK = "blank"
local PROGRESS = "progress"
local AGENTS = "subagents"
-- Tabs on the strip; the others are in its menu.
local ROOM = 3
-- Tabs an agent may list.
local MOST = 8
-- A row of what is in other windows.
local ROW = 32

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

local function is_plugin(id: string): boolean
	return string.sub(id, 1, 7) == "plugin-"
end

-- Every tab's id in the order the user dragged them to, new ones last. Also
-- those not there now, such as one in a window of its own, for when they are.
-- The plugins are in the same order in every chat, in the places this chat
-- has for them.
local function arranged(props: Props, state: State, keep: Kept): { string }
	local ids: { string } = table.clone(keep.order or {})
	for _, tabs in { plugins(props), listed(props) } do
		for _, tab in tabs do
			if not table.find(ids, tab.id) then
				table.insert(ids, tab.id)
			end
		end
	end
	if props.blank and not table.find(ids, BLANK) then
		table.insert(ids, BLANK)
	end
	if props.progress and not table.find(ids, PROGRESS) then table.insert(ids, PROGRESS) end
	if props.agents and not table.find(ids, AGENTS) then
		table.insert(ids, AGENTS)
	end
	local order: { string } = {}
	for _, from in { state.plugins, ids } do
		for _, id in from do
			if is_plugin(id) and table.find(ids, id) and not table.find(order, id) then
				table.insert(order, id)
			end
		end
	end
	local at = 0
	for index, id in ids do
		if is_plugin(id) then
			at += 1
			ids[index] = order[at]
		end
	end
	return ids
end

-- The sub-agents were asked for, and nothing was picked since.
local function asked(props: Props, keep: Kept): boolean
	return props.agents ~= nil and props.agents.n > (keep.heard or 0)
end

-- The tabs to show and the one in front, from what a chat keeps.
local function shown(props: Props, state: State, keep: Kept): Shown
	local there: { [string]: Tab } = {}
	for _, tab in plugins(props) do
		there[tab.id] = tab
	end
	-- The newest of the agent's, else the first plugin.
	local front: string? = nil
	for _, tab in listed(props) do
		there[tab.id] = tab
		if not keep.closed[tab.id] then
			front = tab.id
		end
	end
	if props.blank then
		there[BLANK] = { id = BLANK, title = "New tab" }
	end
	if props.agents then
		there[AGENTS] = { id = AGENTS, title = "Sub-agents" }
	end
	if props.progress then there[PROGRESS] = { id = PROGRESS, title = "Progress" } end
	local target = if props.progress and props.agents and props.agents.job then PROGRESS else AGENTS
	local wanted = asked(props, keep)
	local open: { Tab }, closed: { Tab } = {}, {}
	local first: string? = nil
	for _, id in arranged(props, state, keep) do
		local tab = there[id]
		if tab and keep.closed[id] and not is_plugin(id) and not (id == target and wanted) then
			table.insert(closed, tab)
		elseif tab then
			table.insert(open, tab)
			if is_plugin(id) and (not first or id == keep.stays) then
				first = id
			end
		end
	end
	front = front or first or (if props.blank then BLANK else nil)
	for _, tab in open do
		if tab.id == keep.front or (tab.id == AGENTS and not front) then
			front = tab.id
		end
	end
	if wanted then
		front = target
	end
	-- One a plugin asked for, until the user picks another.
	if props.wanted and props.wanted.n > (keep.sought or 0) and there[`plugin-{props.wanted.mod}`] then
		front = `plugin-{props.wanted.mod}`
	end
	return { open = open, closed = closed, front = front }
end

-- A tab dragged over another, or over the free space after the `last`, and
-- dropped there: on the side of it the pointer is on.
local function dragged(state: State, keep: Kept, msg: any, props: Props)
	local target: string, last = msg.tab_drop, msg.last == true
	local over = state.over
	if msg.phase == "leave" then
		-- The next one may have been told first.
		if over and over.id == target and over.last == last then
			state.over = nil
		end
		return
	end
	state.over = nil
	local id = type(msg.carry) == "table" and msg.carry.panel_tab
	local ids = arranged(props, state, keep)
	local from = table.find(ids, id)
	if not from or id == target or not table.find(ids, target) then
		return
	end
	local after = last or (msg.x or 0) >= 0.5
	if msg.phase == "over" then
		state.over = { id = target, after = after, last = last }
		return
	end
	local front = shown(props, state, keep).front
	if front and is_plugin(front) then
		keep.stays = front
	end
	table.remove(ids, from)
	table.insert(ids, (table.find(ids, target) :: number) + (if after then 1 else 0), id)
	keep.order = ids
	state.plugins = {}
	for _, tab in ids do
		if is_plugin(tab) then
			table.insert(state.plugins, tab)
		end
	end
end

-- The chat's views shown elsewhere: in windows of their own, or hidden. A
-- click brings one forward, or back in sight; the button puts it beside the
-- chat.
local function elsewhere(props: Props): Element?
	local rows: { any } = {}
	for _, view in props.views or {} do
		if view.at ~= "window" and view.at ~= "hidden" then
			continue
		end
		local hidden = view.at == "hidden"
		table.insert(rows, ui.row {
			key = view.id,
			class = "panel-away",
			height = ROW,
			align = "center",
			tooltip = if hidden then "Show it beside the chat" else "Bring its window to the front",
			msg = { place = view.id, at = if hidden then "beside" else "window" },
			ui.icon { name = if hidden then "eye-off" else "picture-in-picture-2", size = "small", tone = "muted" },
			ui.text { view.title, size = "small", truncate = true },
			ui.spacer(),
			not hidden and icon_button {
				icon = if string.sub(view.id, 1, 4) == "tab-" then "panel-right" else "columns-2",
				size = "small",
				tooltip = "Put it beside the chat",
				msg = { place = view.id, at = "beside" },
			},
		})
	end
	if #rows == 0 then
		return nil
	end
	return ui.column {
		class = "panel-elsewhere",
		shrink = false,
		gap = "none",
		ui.text { "In other windows", size = "small", tone = "muted", weight = "medium", style = { padding = { 0, 6, 4, 6 } } },
		-- A chat may have many out: five rows show, the others scroll.
		ui.column { gap = "none", scroll = true, max_height = 5 * ROW, shrink = false, table.unpack(rows) },
	}
end

-- Tells the shell, which keeps whether the chat has an empty tab.
local function blank(props: Props, open: boolean): { any }
	return { { to = "parent", msg = { blank = { chat = props.chat, open = open } } } }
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
		["progress"] = "the current chat’s progress and outstanding questions",
		["plugins"] = "the mods of the `right` region",
		["titles"] = "what those call their tabs, by mod",
		["chat"] = "the chat shown, once started",
		["blank"] = "it has an empty tab, opened with +",
		["mod"] = "the chat's window, once written",
		["listed"] = "the tabs it lists: { id, title }",
		["views"] = "where each of the chat's views shows: { id, title, at }",
		["agents"] = "the chat has had sub-agents: { n, pick }, what of them was last asked for",
		["wanted"] = "the plugin whose tab was last asked for: { n, mod }",
		["width"] = "held as the panel slides, so nothing in it wraps anew",
	},
	styles = {
		[".panel-elsewhere"] = { padding = 8, border = "top", border_color = "border" },
		[".panel-away"] = { padding = { 0, 6 }, gap = 8, radius = 7 },
		[".panel-away:hover"] = { background = "list-hover" },
	},
	example = { id = "example", plugins = {}, chat = "a", views = { { id = "main", title = "Christmas evening", at = "window" }, { id = "pane-notes", title = "Notes", at = "hidden" } } },

	init = function(previous: any): State
		local state = previous or {}
		state.chats = state.chats or {}
		state.menu = false
		state.plugins = state.plugins or {}
		state.over = nil
		return state
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local keep = kept(state, props.chat or props.mod)
		if msg == "menu" then
			state.menu = not state.menu
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.select then
			-- The one left has been seen too, though never picked.
			local left = shown(props, state, keep).front
			if left then
				keep.seen[left] = true
			end
			keep.front, keep.closed[msg.select], keep.seen[msg.select] = msg.select, nil, true
			state.menu = false
			keep.heard = if props.agents then props.agents.n else keep.heard
			keep.sought = if props.wanted then props.wanted.n else keep.sought
		elseif msg.tab_drop then
			dragged(state, keep, msg, props)
		elseif msg.close == BLANK then
			return state, blank(props, false)
		elseif msg.close then
			keep.closed[msg.close] = true
			keep.heard = if props.agents then props.agents.n else keep.heard
		elseif msg.place then
			-- Where its views show is the shell's to say.
			return state, { { to = "parent", msg = msg } }
		elseif msg.add and props.chat then
			keep.front = BLANK
			keep.sought = if props.wanted then props.wanted.n else keep.sought
			keep.heard = if props.agents then props.agents.n else keep.heard
			state.menu = false
			-- A new one comes last, wherever the one before it was dragged.
			local was = not props.blank and keep.order and table.find(keep.order, BLANK)
			if was then
				table.remove(keep.order :: { string }, was)
			end
			-- One at a time: another click brings it back to the front.
			return state, if props.blank then nil else blank(props, true)
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local keep: Kept = state.chats[props.chat or props.mod or NEW] or { front = nil, seen = {}, closed = {} } :: Kept
		local now = shown(props, state, keep)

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
			local agents = not is_plugin(tab.id)
			if index > first and index <= first + ROOM then
				local over = if state.over and state.over.id == tab.id then state.over else nil
				table.insert(strip, {
					id = tab.id,
					label = tab.title,
					tooltip = tab.title,
					closable = agents and tab.id == now.front,
					status = if tab.id ~= BLANK and tab.id ~= AGENTS and tab.id ~= PROGRESS and agents and keep.front and tab.id ~= now.front and not keep.seen[tab.id] then "done" else nil,
					carry = { panel_tab = tab.id },
					accept = { tab_drop = tab.id },
					drop_side = over and (if over.after then "right" else "left"),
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
		elseif front == PROGRESS then
			body = progress_board { id = `expanded-{string.gsub(props.progress.data.board.id, ":", "-")}`, progress = props.progress, expanded = true, wanted = props.agents }
		elseif front == AGENTS and props.chat then
			body = subagents_panel { id = `subagents-{props.chat}`, chat = props.chat, wanted = props.agents }
		elseif front and is_plugin(front) then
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
			width = props.width,
			shrink = false,
			gap = "none",
			ui.row {
				class = "simple-bar",
				state = "joined",
				height = 40,
				shrink = false,
				align = "center",
				gap = "small",
				ui.row {
					grow = true,
					gap = "none",
					style = { clip = true },
					tabs { tabs = strip, selected = front, variant = "compact", in_bar = true },
					-- Dropped past the last one, a tab goes after it.
					#strip > 0 and ui.row { grow = true, accept = { tab_drop = strip[#strip].id, last = true } },
				},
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
			},
			body,
			elsewhere(props),
		}
	end,
}
