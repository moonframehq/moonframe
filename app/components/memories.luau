-- The brain button and its panel: what the user and their agents asked to
-- remember. The pinned, which every new chat is told, come first, then the
-- newest, after what agents saved and the user has not kept yet; a search
-- finds by words. Each can be pinned, corrected and
-- forgotten in place. The button pops up with the first memory, and a dot
-- on it says an agent saved one since the panel was last open. The
-- `memories` provider keeps them (crates/moonframe-memories) and hears only
-- the mods in its `managers`.

local icon_button = use "icon-button"
local memory_find = use "memory-find"
local search_field = use "search-field"
local switch = use "switch"

type Memory = { id: string, text: string, every: boolean, pinned: boolean, waiting: boolean?, instead: string?, agent: string?, window: string?, time: number? }

type Props = {
	id: string?,
	bare: boolean?,
	memories: any?,
	titles: { [string]: string }?,
	name: string?,
	room: { width: number, height: number }?,
	opened: any,
	closed: any,
	learn: any,
	to: string?,
}

type State = {
	open: boolean,
	query: string,
	-- What the search found, whole, as the list has only the newest; nil
	-- without one.
	found: { Memory }?,
	all: boolean,
	-- The memory being changed, or `NEW`, and what is typed.
	editing: string?,
	draft: string,
	every: boolean,
	-- Counts up as a field is to show another text.
	seq: number,
	-- The one just forgotten, to bring back.
	forgotten: { id: string, text: string }?,
	problem: string?,
	-- The newest memory there was when the panel last showed: ids only grow.
	seen: number,
}

local NEW = "new"
-- Shown until "Show all".
local RECENT = 5
-- And then: a search finds the others.
local MOST = 100

local function tell(props: Props, msg: any): any
	return { to = props.to or "provider:memories", msg = msg }
end

local function edit(state: State, id: string?, text: string, every: boolean)
	state.editing, state.draft, state.every = id, text, every
	state.seq += 1
	state.problem = nil
end

local function editor(state: State, props: Props): Element
	return ui.column {
		class = "memories-editor",
		shrink = false,
		ui.input {
			id = `memories-text-{state.seq}`,
			value = state.draft,
			placeholder = "Something to remember",
			multiline = true,
			rows = 2,
			focus = true,
			change = "draft",
			submit = "save",
		},
		ui.row {
			gap = "small",
			align = "center",
			switch { on = state.every, small = true, label = if props.name then `In every app, not only {props.name}` else "In every app", msg = "every" },
			ui.spacer(),
			ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
			ui.button { "Save", small = true, variant = "primary", disabled = string.match(state.draft, "%S") == nil, msg = "save" },
		},
	}
end

-- Who it is from: the window `past` is no chat's, but the user's chats in other
-- apps, out of which they picked it.
local function origin(memory: Memory, titles: { [string]: string }): string
	if memory.window == "past" then
		return "From your past chats"
	elseif memory.agent == nil then
		return "You wrote it"
	end
	return memory.window and titles[memory.window] or "From a chat"
end

local function row(memory: Memory, state: State, props: Props): Element
	if state.editing == memory.id then
		return editor(state, props)
	end
	local from = origin(memory, props.titles or {})
	return ui.row {
		key = `memory-{memory.id}`,
		class = "memories-row",
		align = "start",
		shrink = false,
		if memory.waiting then icon_button { icon = "check", size = "small", tone = "accent", tooltip = "Keep: chats may find it", msg = { keep = memory.id } } else icon_button {
			icon = "pin",
			size = "small",
			tone = if memory.pinned then "accent" else nil,
			tooltip = if memory.pinned then "Unpin" else "Pin: tell every new chat",
			msg = { pin = memory.id, on = not memory.pinned },
		},
		ui.column {
			class = "memories-words",
			grow = true,
			gap = "none",
			ui.text { memory.text, wrap = true },
			memory.waiting and memory.instead and ui.text { `Instead of: {memory.instead}`, size = "small", tone = "muted", wrap = true },
			ui.text { `{if memory.every then "Every app" else props.name or "This app"} · {from}`, size = "small", tone = "muted", truncate = true },
		},
		ui.row {
			class = "memories-actions",
			shrink = false,
			gap = "none",
			icon_button { icon = "pencil", size = "small", tooltip = "Edit", msg = { edit = memory.id } },
			icon_button { icon = "trash-2", size = "small", tooltip = "Forget", msg = { forget = memory.id } },
		},
	}
end

local function heading(text: string, detail: string?): Element
	return ui.row {
		class = "memories-heading",
		align = "center",
		shrink = false,
		ui.text { text, size = "small", tone = "muted", weight = "medium" },
		ui.spacer(),
		detail and ui.text { detail, size = "small", tone = "muted" },
	}
end

local function find(props: Props, state: State, id: string): Memory?
	for _, list in { (props.memories and props.memories.list) or {}, state.found or {} } do
		for _, memory: Memory in list do
			if memory.id == id then
				return memory
			end
		end
	end
	return nil
end

-- The newest memory's number, and how many agents saved after `seen`.
local function news(props: Props, seen: number): (number, number)
	local newest, fresh = seen, 0
	for _, memory: Memory in (props.memories and props.memories.list) or {} do
		local number = tonumber(memory.id) or 0
		newest = math.max(newest, number)
		if memory.agent ~= nil and number > seen then
			fresh += 1
		end
	end
	return newest, fresh
end

-- The rows under the search field, and how many more there are.
local function listed(state: State, props: Props): ({ any }, number)
	local list: { Memory } = (props.memories and props.memories.list) or {}
	local rows: { any } = {}
	if state.found then
		for _, memory in state.found do
			table.insert(rows, row(find(props, state, memory.id) or memory, state, props))
		end
		return rows, 0
	end
	local pinned, waiting, others = 0, 0, 0
	for _, memory in list do
		if memory.pinned then
			if pinned == 0 then
				table.insert(rows, heading("Pinned", "Told to every new chat"))
			end
			pinned += 1
			table.insert(rows, row(memory, state, props))
		end
	end
	for _, memory in list do
		if memory.waiting and not memory.pinned then
			waiting += 1
			if waiting == 1 then
				table.insert(rows, heading("For you to keep", "No other chat knows yet"))
			end
			table.insert(rows, row(memory, state, props))
		end
	end
	local most = if state.all then MOST else RECENT
	for _, memory in list do
		if not memory.pinned and not memory.waiting then
			others += 1
			if others == 1 then
				table.insert(rows, heading(if pinned + waiting > 0 then "Others" else "Newest", "Found when a chat needs them"))
			end
			if others <= most then
				table.insert(rows, row(memory, state, props))
			end
		end
	end
	return rows, others - math.min(others, most)
end

return component {
	title = "Memories",
	category = "Agents",
	icon = "brain",
	description = "The brain button: what the user and their agents asked to remember, to search, pin for every new chat, correct and forget.",
	when = "In the bar of an app with chats that has the `memories` provider (`app.memories`); the mod that draws it must be in the provider's `managers`. `agent-chat` shows what a chat recalled and saved by itself.",
	props = {
		["id"] = "names it, as an app draws one: \"memories\"",
		["bare"] = "only what the panel shows, for an app that draws the button and the popover itself: it sends `closed` as Escape leaves an empty search",
		["memories"] = "`app.memories`; nothing shows without it, nor until there is a memory",
		["titles"] = "the chats' names by the window each writes, to say where a memory is from",
		["name"] = "the app's name, for the memories that are only its own",
		["room"] = "what the app's window grows to, at least, for the panel to fit: { width, height }",
		["opened"] = "sent to the parent as the panel opens",
		["closed"] = "and as it closes",
		["learn"] = "sent to the parent by a link that offers to learn from the user's chats in other apps; no link without it",
		["to"] = "where changes go (default \"provider:memories\")",
	},
	styles = {
		[".memories"] = { padding = 4, gap = 8 },
		[".memories-button"] = { transition = "pop 340ms cubic-bezier(0.3, 1.5, 0.6, 1)" },
		-- Its delay is for the first memory: the dot follows the brain.
		[".memories-dot"] = { width = 8, height = 8, radius = 5, background = "accent", transition = "240ms cubic-bezier(0.3, 1.6, 0.6, 1) 260ms" },
		[".memories-dot:none"] = { width = 0, height = 0, transition = "160ms ease-in" },
		[".memories-row"] = { padding = { 6, 4 }, radius = 8, gap = 4 },
		[".memories-row:hover"] = { background = "list-hover" },
		[".memories-words"] = { padding = { 3, 0, 0, 0 } },
		[".memories-actions"] = { opacity = 0 },
		[".memories-row:hover .memories-actions"] = { opacity = 1 },
		[".memories-heading"] = { padding = { 8, 8, 2, 8 } },
		[".memories-editor"] = { padding = 10, gap = 8, radius = 10, background = "card", border = "all", border_color = "border" },
		[".memories-undo"] = { padding = { 2, 2, 2, 10 }, radius = 8, background = "secondary" },
	},
	example = {
		id = "example",
		name = "Simple",
		memories = {
			available = true,
			tools = true,
			count = 2,
			list = {
				{ id = "1", text = "Keep answers short, and lead with the recommendation.", every = true, pinned = true },
				{ id = "2", text = "Takes the train rather than a flight when it is under six hours.", every = false, pinned = false, agent = "claude" },
			},
		},
		to = "demo",
	},
	usage = [[
local memories = use "memories"

-- in the shell's bar; providers/memories/provider.toml has `managers = ["shell"]`:
memories { id = "memories", memories = app.memories, name = "Simple" }
]],

	init = function(previous: any, props: Props): any
		local state = previous or {}
		local fresh: State = { open = props.bare == true, query = "", all = false, draft = state.draft or "", editing = nil, every = state.every == true, seq = 0, seen = state.seen or 0 }
		-- Drawn is open; another app may have changed them.
		return fresh, if props.bare then { tell(props, { look = true }) } else nil
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local kind = if type(msg) == "table" then msg.msg else msg
		if kind == "toggle" or kind == "close" or kind == "open" then
			local open = kind == "open" or (kind == "toggle" and not state.open)
			if open == state.open then
				return state, nil
			end
			state.open, state.query, state.found, state.all = open, "", nil, false
			state.forgotten = nil
			-- On closing too, for what was saved while it showed.
			state.seen = news(props, state.seen)
			edit(state, nil, "", false)
			local sends: { any } = {}
			if open then
				-- Another app may have changed them.
				table.insert(sends, tell(props, { look = true }))
				if props.room then
					table.insert(sends, { to = "app:grow", msg = props.room })
				end
			end
			local told = if open then props.opened else props.closed
			if told ~= nil then
				table.insert(sends, { to = "parent", msg = told })
			end
			return state, sends
		elseif kind == "query" then
			state.query = msg.value or ""
			if string.match(state.query, "%S") == nil then
				state.found = nil
				return state, nil
			end
			return state, { tell(props, { search = state.query }) }
		elseif kind == "clear" then
			if state.query == "" then
				-- Bare, it is open until its parent takes it away.
				state.open = props.bare == true
				state.seen = news(props, state.seen)
				return state, if props.closed ~= nil then { { to = "parent", msg = props.closed } } else nil
			end
			state.query, state.found = "", nil
		elseif kind == "learn" and props.learn ~= nil then
			state.open, state.query, state.found = false, "", nil
			state.seen = news(props, state.seen)
			local sends: { any } = { { to = "parent", msg = props.learn } }
			if props.closed ~= nil then
				table.insert(sends, 1, { to = "parent", msg = props.closed })
			end
			return state, sends
		elseif kind == "all" then
			state.all = true
		elseif kind == "new" then
			edit(state, NEW, "", false)
		elseif kind == "draft" then
			state.draft = msg.value or ""
		elseif kind == "every" then
			state.every = not state.every
		elseif kind == "cancel" then
			edit(state, nil, "", false)
		elseif kind == "save" then
			-- The button, or the keys in the field, with its text.
			local text = if type(msg) == "table" and msg.value then msg.value else state.draft
			if state.editing == nil or string.match(text, "%S") == nil then
				return state, nil
			end
			state.draft = text
			if state.editing == NEW then
				return state, { tell(props, { add = { text = text, every = state.every }, id = "save" }) }
			end
			return state, { tell(props, { change = state.editing, text = text, every = state.every, id = "save" }) }
		elseif kind == "undo" then
			local forgotten = state.forgotten
			state.forgotten = nil
			return state, if forgotten then { tell(props, { restore = forgotten.id }) } else nil
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.reply == "save" then
			if msg.ok then
				edit(state, nil, "", false)
			else
				state.problem = msg.error
			end
		elseif msg.action == "search" and msg.ok then
			-- One for words typed since is on its way.
			if msg.search == state.query then
				state.found = msg.found
			end
		elseif msg.reply ~= nil then
			state.problem = if msg.ok then nil else msg.error
		elseif msg.edit then
			local memory = find(props, state, msg.edit)
			if memory then
				edit(state, memory.id, memory.text, memory.every)
			end
		elseif msg.keep then
			return state, { tell(props, { keep = msg.keep }) }
		elseif msg.pin then
			return state, { tell(props, { change = msg.pin, pinned = msg.on }) }
		elseif msg.forget then
			local memory = find(props, state, msg.forget)
			state.forgotten = memory and { id = memory.id, text = memory.text }
			return state, { tell(props, { forget = msg.forget }) }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		local memories = props.memories
		if memories == nil and props.bare then
			return ui.text { "Memories aren't there. Turn the plugin off and on again.", size = "small", tone = "muted", wrap = true }
		end
		if memories == nil then
			-- A build, or an app, without the provider.
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		local count = memories.count or 0
		local _, fresh = news(props, state.seen)
		if state.open then
			fresh = 0
		end
		-- Without the keyed seat an empty row is not known to have been drawn,
		-- and the first memory's button would not pop up. The dot is there
		-- before it too, to grow after it. Both are only there once the
		-- provider is, so a launch does not play them.
		local function bar(button: Element?): Element
			return ui.row {
				gap = "none",
				shrink = false,
				-- With no button it takes no place, nor the gap beside one.
				float = if button then nil else "top-left",
				ui.row { key = "seat", width = 0, shrink = false },
				button and ui.row { key = "button", class = "memories-button", gap = "none", shrink = false, button },
				ui.row {
					key = "news",
					width = 0,
					height = 26,
					shrink = false,
					ui.row {
						width = 8,
						height = 8,
						align = "center",
						justify = "center",
						float = { top = 2, right = 2 },
						ui.row { class = "memories-dot", state = if fresh > 0 then "new" else "none" },
					},
				},
			}
		end
		if count == 0 and not state.open and memories.error == nil then
			return bar(nil)
		end
		local button = icon_button { icon = "brain", size = "small", tooltip = if fresh > 0 then `Memories, {fresh} new` else "Memories", active = state.open, msg = "toggle" }
		if not state.open then
			return bar(button)
		end
		local rows, more = listed(state, props)
		local content = ui.column {
			class = "memories",
			ui.row {
				align = "center",
				style = { padding = { 0, 0, 0, 8 } },
				ui.text { "Memories", weight = "semibold" },
				ui.spacer(),
				memories.available and icon_button { icon = "plus", size = "small", tooltip = "Add a memory", msg = "new" },
			},
			count > 0 and search_field {
				id = "memories-search",
				value = state.query,
				placeholder = `Search {count} {if count == 1 then "memory" else "memories"}`,
				icon = true,
				focus = state.editing == nil,
				change = "query",
				cancel = "clear",
			},
			state.editing == NEW and editor(state, props),
			-- What is found is searched anew once any memory changed.
			state.found and memory_find { id = `again-{memories.revision}`, ask = { search = state.query }, to = props.to },
			#rows > 0 and ui.column { gap = "none", scroll = true, max_height = 360, shrink = false, table.unpack(rows) },
			#rows == 0 and state.editing ~= NEW and memories.available and ui.column {
				align = "center",
				gap = "small",
				style = { padding = { 16, 20 } },
				ui.icon { name = "brain", tone = "muted" },
				ui.text {
					if state.found then "Nothing remembered about that." else "Nothing remembered yet. Tell a chat what to keep in mind, or add it here.",
					size = "small",
					tone = "muted",
					wrap = true,
				},
			},
			more > 0 and ui.row { justify = "center", ui.button { `Show {if state.all then "fewer" else "all"}`, small = true, variant = "ghost", disabled = state.all, msg = "all" } },
			state.forgotten and ui.row {
				class = "memories-undo",
				align = "center",
				gap = "small",
				ui.text { `Forgot: {state.forgotten.text}`, size = "small", tone = "muted", truncate = true },
				ui.spacer(),
				ui.button { "Undo", small = true, variant = "ghost", msg = "undo" },
			},
			props.learn ~= nil and memories.available and ui.row { ui.button { "Learn from My Past Chats…", icon = "history", small = true, variant = "ghost", msg = "learn" } },
			(state.problem or memories.error) and ui.text { state.problem or memories.error, size = "small", tone = "danger", wrap = true },
		}
		if props.bare then
			return content
		end
		return bar(ui.popover {
			open = true,
			dismiss = "close",
			side = "bottom",
			align = "end",
			gap = 6,
			width = 400,
			content = content,
			button,
		})
	end,
}
