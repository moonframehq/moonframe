-- The same scroll position and cards survive the change from thumbnails to
-- full previews. Only a new launch picks a different set.
local chat_empty = use "chat-empty"
local example_picture = use "example-picture"
local history_watch = use "history-watch"

type Preview = { id: string, title: string, picture: any?, icon: string?, unread: boolean? }
type Kept = { launch: number?, ids: { string }? }
type Props = {
	id: string?, examples: { Preview }, launches: number?, first: boolean?, height: number?, room: any,
	suggestions: { any }?, welcome: Kept?,
}
type State = {
	launch: number, ids: { string }, over: boolean, width: number, page: number,
	left: boolean, right: boolean, reveal: { x: number, seq: number }?,
}

local FEATURED = 6
local GAP = 8
local COMPACT = 248
local LABELS: { [string]: string } = {
	-- keep-sorted start
	factory = "Agent Factory",
	hours = "Time tracker",
	leads = "Sales tracker",
	mission = "Agent monitor",
	morning = "Morning brief",
	move = "Move planner",
	offers = "Job offers",
	office = "Agent office",
	["own-chats"] = "Chat explorer",
	run = "10k training",
	stack = "App stack",
	star = "Moonframe",
	toast = "Wedding toast",
	trip = "Big Sur trip",
	verbs = "Spanish verbs",
	-- keep-sorted end
}

-- Keep the featured IDs as examples are opened. Reconcile the list with
-- the installed plugins, which can change while Simple is running.
local function featured(props: Props, kept: { string }): ({ string }, { [string]: Preview })
	local by_id: { [string]: Preview }, ids: { string }, used: { [string]: boolean } = {}, {}, {}
	for _, item in props.examples do
		by_id[item.id] = item
	end
	local function add(id: string)
		if by_id[id] and not used[id] and #ids < FEATURED then
			table.insert(ids, id)
			used[id] = true
		end
	end
	for _, id in kept do add(id) end
	if #ids == FEATURED then return ids, by_id end
	if props.first then add("factory") end
	if #ids == FEATURED then return ids, by_id end
	local count = #props.examples
	for _, unread in { true, false } do
		for step = 0, count - 1 do
			if #ids == FEATURED then return ids, by_id end
			local item = props.examples[((props.launches or 0) * 3 + step) % count + 1]
			if (item.unread == true) == unread then add(item.id) end
		end
	end
	return ids, by_id
end

local function same_ids(a: { string }, b: { string }): boolean
	if #a ~= #b then return false end
	for i, id in a do
		if b[i] ~= id then return false end
	end
	return true
end

-- Leave the leading edge of the next example visible. With more room,
-- fit more whole cards before it.
local function across(width: number): number
	return math.max(1, math.floor((width - 36) / 182))
end

local function stride(width: number): number
	return math.clamp(math.floor((width - 36) / across(width)), 150, 216)
end

local function card(item: Preview, width: number, large: boolean): Element
	local picture = item.picture
	local preview = if picture then example_picture { picture = picture, width = if large then width - 2 else 74 }
		else ui.icon { name = (item.icon or "sparkles") :: any, tone = "muted" }
	local label = if large then item.title else LABELS[item.id] or item.title
	local tile: (StackProps) -> Element = if large then ui.column else ui.row
	local art = if large and picture then preview
		elseif large then ui.row {
			height = math.floor((width - 2) * 104 / 206), shrink = false, align = "center", justify = "center",
			style = { background = "secondary/60" }, preview,
		}
		else ui.row {
			width = 47, height = 38, shrink = false, align = "center", justify = "center",
			style = { radius = 6, clip = true }, preview,
		}
	return tile {
		key = item.id, class = "welcome-tile", state = if large then "large" else nil,
		width = width, shrink = false, align = if large then "stretch" else "center",
		msg = { example = item.id }, accessibility_label = item.title, tooltip = item.title,
		art,
		ui.row {
			align = "center", style = if large then { padding = { 9, 10 } } else nil,
			ui.text { label, size = "small", weight = "medium", truncate = true },
		},
	}
end

-- A prompt belongs to the enclosing agent-chat. A saved window opens
-- in its parent, the shell, as it does without the shelf.
local function chips(suggestions: { any }): Element
	local items = {}
	for _, suggestion in suggestions do
		if type(suggestion) == "string" then
			table.insert(items, { label = suggestion, to = "parent" })
		else
			local item = table.clone(suggestion)
			item.to = if item.to == "parent" then "shell" else "parent"
			table.insert(items, item)
		end
	end
	return ui.column { shrink = false, chat_empty { title = "", suggestions = items, compact = true } }
end

local function stack(count: number, large: boolean): Element
	local label = if count > 0 then `Browse {count} more examples` else "Browse examples"
	return ui.column {
		key = "gallery", width = 76, shrink = false, align = "center", justify = "center",
		gap = "small", msg = "examples", tooltip = label, accessibility_label = label,
		ui.row {
			width = 44, height = 38,
			ui.row { class = "welcome-back", float = { top = 0, left = 9 } },
			ui.row { class = "welcome-back", float = { top = 3, left = 1 } },
			ui.row {
				class = "welcome-front", float = { top = 6, left = 5 }, align = "center", justify = "center",
				if count > 0 then ui.text { `+{count}`, size = "small", weight = "medium" } else ui.icon { name = "layout-grid", size = "small" },
			},
		},
		large and ui.text { "More", size = "small", tone = "muted" },
	}
end

local function edge(left: boolean, over: boolean): Element
	local side = if left then "left" else "right"
	return ui.column {
		width = 38, float = if left then { top = 0, bottom = 0, left = 0 } else { top = 0, bottom = 0, right = 0 },
		justify = "center", align = if left then "start" else "end",
		style = { gradient = { from = "background/0", to = "background", angle = if left then 270 else 90 } },
		over and ui.row {
			class = "welcome-arrow", align = "center", justify = "center",
			msg = { step = if left then -1 else 1 }, tooltip = if left then "Previous examples" else "Next examples",
			ui.icon { name = `chevron-{side}` :: any, size = 16 },
		},
	}
end

return component {
	title = "Simple Welcome",
	category = "Simple",
	icon = "sparkles",
	description = "A scrollable row of example apps with compact thumbnails or full previews.",
	when = "Over the composer in an unseeded new chat.",
	props = {
		["examples"] = "examples available with the installed plugins",
		["launches"] = "launch number for the featured selection",
		["first"] = "make room on first launch and feature the agent factory",
		["suggestions"] = "prompts and saved windows above the composer",
		["height"] = "available seat height",
		["room"] = "message to the shell for first-run sizing",
		["welcome"] = "the shell's kept launch and featured IDs across seats",
	},
	styles = {
		[".welcome-tile"] = { background = "card", border = "all", border_color = "border", radius = 10, clip = true, padding = 5, gap = 9 },
		[".welcome-tile:large"] = { padding = 0, gap = 0 },
		[".welcome-tile:hover"] = { border_color = "muted-foreground/60" },
		[".welcome-back"] = { width = 34, height = 30, radius = 7, background = "secondary", border = "all", border_color = "border" },
		[".welcome-front"] = { width = 34, height = 30, radius = 7, background = "card", border = "all", border_color = "border" },
		[".welcome-arrow"] = { width = 28, height = 28, radius = 14, background = "card", border = "all", border_color = "border", shadow = "small" },
		[".welcome-arrow:hover"] = { background = "secondary" },
	},
	example = { examples = { { id = "factory", title = "Run a factory of agents" } } },

	init = function(previous: State?, props: Props)
		local launch = props.launches or 0
		local kept = if props.welcome and props.welcome.launch ~= nil then props.welcome else previous
		local same = kept ~= nil and kept.launch == launch
		local ids = featured(props, if same and kept then kept.ids or {} else {})
		local state: State = {
			launch = launch, ids = ids,
			width = 640, page = 0, left = false, right = false, over = false,
		}
		local sends: { any } = {}
		if props.welcome and (not same or not same_ids(ids, kept and kept.ids or {})) then
			table.insert(sends, { to = "shell", msg = { welcome_keep = { launch = launch, ids = ids } } })
		end
		if not same and props.room then
			if props.first then
				table.insert(sends, { to = "shell", msg = props.room })
			elseif props.height and props.height < COMPACT then
				table.insert(sends, { to = "shell", msg = "welcome-compact" })
			end
		end
		return state, if #sends > 0 then sends else nil
	end,

	update = function(state: State, msg: any, props: Props)
		if type(msg) ~= "table" then return state, { { to = "shell", msg = msg } } end
		if msg.measured then
			local width, x = msg.width, msg.x
			if width <= 0 then return nil end
			local left, right = x > 1, x + width < msg.content_width - 1
			local page = math.round(x / stride(width))
			if width == state.width and left == state.left and right == state.right and page == state.page then return nil end
			state.left, state.right, state.width, state.page = left, right, width, page
			return state
		elseif msg.msg == "cards" then
			local over = msg.phase ~= "leave"
			if over == state.over then return nil end
			state.over = over
			return state
		elseif msg.step then
			local target = math.max(0, state.page + msg.step * math.min(2, across(state.width)))
			state.reveal = { x = target * stride(state.width), seq = if state.reveal then state.reveal.seq + 1 else 1 }
			return state
		elseif msg.keep then
			if same_ids(msg.keep, state.ids) then return nil end
			state.ids = msg.keep
			return state, if props.welcome then { { to = "shell", msg = { welcome_keep = { launch = state.launch, ids = state.ids } } } } else nil
		end
		return state, { { to = "shell", msg = msg } }
	end,

	build = function(props: Props, state: State)
		local height = props.height or 516
		local large = height >= 344
		local cards: { any } = {}
		local width = stride(state.width) - GAP
		local ids, by_id = featured(props, state.ids)
		local sync = not same_ids(ids, state.ids)
		for _, id in ids do
			table.insert(cards, card(by_id[id], width, large))
		end
		table.insert(cards, stack(#props.examples - #ids, large))
		return ui.column {
			grow = true, justify = "end", gap = "none",
			height >= 424 and ui.column {
				align = "center", gap = "small", style = { padding = { 0, 0, 20, 0 } },
				ui.text { "You ask. Simple builds the window.", size = "title", weight = "semibold", wrap = true },
				ui.text { "Open one and try it. No setup needed.", tone = "muted", wrap = true },
			},
			ui.row {
				key = "shelf", style = { margin = { 0, 20, 14, 20 } }, shrink = false, pointer = "cards", hover = true,
				ui.row {
					key = "examples", grow = true, width = 0, scroll = "x", scrollbar = false,
					measure = { measured = true }, scroll_to = if state.reveal then { x = state.reveal.x, seq = state.reveal.seq } else nil,
					style = { gap = GAP }, table.unpack(cards),
				},
				state.left and edge(true, state.over),
				state.right and edge(false, state.over),
			},
			height >= 240 and props.suggestions and #props.suggestions > 0 and chips(props.suggestions),
			sync and history_watch { id = "keep", msg = { keep = ids } },
		}
	end,
}
