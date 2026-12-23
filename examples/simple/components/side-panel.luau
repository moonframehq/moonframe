-- The panel on the right, as tabs: one for each plugin of the `right` region,
-- then those the chat's agent opened. The agent lists its tabs in its window's
-- `tab.props.tabs` and draws each one when its `view` is mounted with
-- `props.tab` (components/simple-chat tells it how), so they are part of the
-- one file it may write. `+` asks the agent for one.

local icon_button = use "icon-button"
local menu = use "menu"
local tabs = use "tabs"

type Tab = { id: string, title: string }

type Props = {
	id: string?,
	-- The plugins' mods, and what each calls its tab, by mod.
	plugins: { string },
	titles: { [string]: string }?,
	-- The chat shown, once started, whether its agent can be asked, the
	-- prompts it is at or has waiting, and the newest entry of the chat.
	chat: string?,
	live: boolean?,
	prompts: { string }?,
	newest: string?,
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
	-- What the chat was as `+` was clicked, until its answer.
	asked: { newest: string?, count: number }?,
	-- Why the agent could not be asked.
	error: string?,
}

type State = { chats: { [string]: Kept }, menu: boolean }

local NEW = ""
local BUILDING = "building"
-- Tabs on the strip; the others are in its menu.
local ROOM = 3
-- Tabs an agent may list.
local MOST = 8

-- How a reply names the chat it is about, as another may show by then.
local REPLY = "side-panel:"

local ASK = "Show me this in a tab."
-- For the agent alone, as an earlier chat was started without it.
local HOW = [==[The user pressed + over the side panel: they want what you are discussing as a small live view in a tab of it, beside this chat. Pick what would help most (figures, a chart, a table, a tool with sliders, a checklist) and build it now, without asking first.
Tabs are part of your one window file, main.luau in your working folder. Add one to `tab.props.tabs`, and draw it when `props.tab` is its id:
```lua
return mod {
	tab = { title = "Trip", icon = "map", props = { tabs = { { id = "budget", title = "Budget" } } } },
	agents = true,
	view = function(state, app, props)
		if props and props.tab == "budget" then
			return ui.column { grow = true, scroll = true, padding = "large", gap = "normal", ui.text "What the trip costs" }
		end
		return ui.column {} -- the window beside the chat, as it was
	end,
}
```
Keep the window and the tabs already there. With no window yet, add `window = false` to `props`: only the tabs show. A tab is about 320 wide, and each keeps a `state` of its own. An id is letters, digits and `-`; the title is one or two words.]==]

local function kept(state: State, chat: string?): Kept
	local key = chat or NEW
	local found = state.chats[key]
	if not found then
		local fresh: Kept = { front = nil, seen = {}, closed = {}, asked = nil }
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

-- Whether the agent is still at what `+` asked for.
local function building(props: Props, keep: Kept, count: number): boolean
	local asked = keep.asked
	if not asked or count > asked.count then
		return false
	end
	return props.live == true and (props.newest == asked.newest or table.find(props.prompts or {}, ASK) ~= nil)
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
	if building(props, keep, #own) then
		table.insert(open, { id = BUILDING, title = "New tab" })
		front = BUILDING
	end
	for _, tab in open do
		if tab.id == keep.front then
			front = tab.id
		end
	end
	return { open = open, closed = closed, front = front }
end

local function hint(icon: any, title: string, about: string, spin: boolean?): Element
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		gap = "small",
		style = { padding = 24 },
		ui.icon { name = icon, tone = "muted", spin = spin },
		ui.text { title, weight = "medium" },
		ui.text { about, size = "small", tone = "muted", wrap = true },
	}
end

return component {
	title = "Side Panel",
	category = "Simple",
	icon = "panel-right",
	description = "The panel on the right: a tab for each plugin and for each view the chat's agent opened, and + to ask for one.",
	when = "Simple's shell only.",
	props = {
		["plugins"] = "the mods of the `right` region",
		["titles"] = "what those call their tabs, by mod",
		["chat"] = "the chat shown, once started",
		["live"] = "its agent can be asked for a tab",
		["prompts"] = "the prompts its agent is at or has waiting",
		["newest"] = "the chat's newest entry",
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
		elseif msg.close == BUILDING then
			keep.asked = nil
		elseif msg.close then
			keep.closed[msg.close] = true
		elseif msg.ask and props.chat then
			keep.asked = msg.ask
			keep.front = BUILDING
			keep.error = nil
			return state, { { to = "provider:chat", msg = { prompt = ASK, context = HOW, chat = props.chat, id = REPLY .. props.chat } } }
		elseif type(msg.reply) == "string" and string.sub(msg.reply, 1, #REPLY) == REPLY then
			if not msg.ok then
				local of = kept(state, string.sub(msg.reply, #REPLY + 1))
				of.asked = nil
				of.error = msg.error or "The agent could not be asked."
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local keep: Kept = state.chats[props.chat or props.mod or NEW] or { front = nil, seen = {}, closed = {}, asked = nil } :: Kept
		local now = shown(props, keep)
		local own = #listed(props)
		local busy = building(props, keep, own)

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
					status = if tab.id == BUILDING then "working" elseif agents and keep.front and tab.id ~= now.front and not keep.seen[tab.id] then "done" else nil,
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
		if front == BUILDING then
			body = hint("loader-circle", "Building a tab", "The agent picks what to show from your chat.", true)
		elseif front and string.sub(front, 1, 7) == "plugin-" then
			body = ui.mount(string.sub(front, 8))
		elseif front then
			body = ui.mount { props.mod :: string, id = front, props = { tab = string.sub(front, 6) } }
		elseif props.chat then
			body = hint("panel-right", "No tabs yet", "Press + and the agent shows what you are talking about here.")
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
					-- Not over the tab it just opened.
					tooltip = if busy then nil else "Ask the agent for a tab",
					disabled = busy or not props.live,
					msg = { ask = { newest = props.newest, count = own } },
				},
				icon_button { icon = "panel-right", size = "small", tooltip = "Hide the panel", msg = "hide" },
			},
			keep.error and ui.text { keep.error, size = "small", tone = "danger", wrap = true, style = { padding = { 0, 14, 8, 14 } } },
			body,
		}
	end,
}
