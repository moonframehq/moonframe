-- The list of a `work-list`: its counts, which filter it, over its rows in
-- groups. Comfortable has two lines and the next step on each row; compact
-- one line. Clicking a row or its button opens the item: nothing is done here.

local icon_button = use "icon-button"
local pill = use "pill"
local work_list_data = use "work-list-data"
local data: any = work_list_data {}

type Props = {
	lines: { any },
	stages: { any },
	counts: { [string]: number },
	doing: any,
	state: any,
	title: string?,
	note: string?,
	refresh: boolean?,
	busy: boolean?,
	works: boolean?,
	empty: string?,
}

local HEADING, ROW, THIN = 34, 56, 30
-- Under this the reason goes, or a button.
local NARROW = 460

local function small(text: any, tone: string?): any
	return ui.text { tostring(text), size = "small", tone = (tone or "muted") :: any, truncate = true }
end

local function dot(tone: string?): any
	return ui.row { width = 8, height = 8, shrink = false, style = { background = data.color(tone) :: any, radius = 4 } }
end

-- What a chat is doing for the item, or how long ago it changed.
local function aside(item: any, doing: any): any
	local chat = doing[item.id]
	if chat and chat.state == "working" then
		return ui.icon { name = "loader-circle", size = "small", spin = true, tone = "accent" }
	elseif chat then
		return ui.icon { name = "message-square", size = "small", tone = if chat.state == "waiting" then "accent" else "muted" }
	end
	return item.age and small(item.age)
end

-- Counts as tiles, or as pills in the compact look or where there is no room.
local function filters(props: Props, compact: boolean): any
	local only = props.state.only
	local drawn: { any } = {}
	for _, stage in props.stages do
		local number, on = props.counts[stage.id] or 0, only == stage.id
		local label = stage.label or stage.title
		if compact then
			if number > 0 or on then
				table.insert(drawn, ui.row { class = "work-list-pill", hug = true, shrink = false, align = "center", selected = on, msg = { only = stage.id }, dot(stage.tone), ui.text { label, size = "small", weight = "medium" }, small(number) })
			end
			continue
		end
		local tone = if number == 0 then "muted" elseif stage.tone == "danger" or stage.tone == "accent" then stage.tone else nil
		table.insert(drawn, ui.column { class = "work-list-tile", grow = true, gap = "none", align = "center", selected = on, msg = { only = stage.id }, ui.text { tostring(number), class = "work-list-number", tone = tone }, small(label) })
	end
	if #drawn == 0 then
		return nil
	elseif compact then
		return ui.row { class = "work-list-pills", shrink = false, gap = "small", wrap = true, table.unpack(drawn) }
	end
	return ui.row { class = "work-list-tiles", shrink = false, gap = "none", table.unpack(drawn) }
end

local function comfortable(line: any, props: Props): any
	local item, state = line.item, props.state
	local why, tone = data.why(item, props.doing)
	local chosen = item.id == state.selected
	local round = { if line.first then 9 else 0, if line.first then 9 else 0, if line.last then 9 else 0, if line.last then 9 else 0 }
	-- A group is one outlined box, of which each row draws its part.
	return ui.row {
		key = data.key(item.id),
		height = ROW,
		style = { padding = { if line.first then 1 else 0, 1, 1, 1 }, margin = { 0, 18 }, background = "border", radius = round },
		ui.row {
			class = "work-list-row",
			grow = true,
			align = "center",
			style = { radius = round },
			selected = chosen,
			msg = { open = item.id },
			dot(tone),
			ui.column {
				grow = true,
				gap = "none",
				style = { gap = 2, clip = true },
				ui.row { align = "center", gap = "small", ui.text { item.title, weight = "medium", truncate = true }, item.more and pill { label = `+{item.more}` } },
				ui.row {
					align = "center",
					gap = "small",
					item.ref and ui.row { hug = true, shrink = false, ui.text { item.ref, class = "work-list-ref" } },
					why and small(why, if tone == "danger" then "danger" else nil),
				},
			},
			item.act and state.width >= NARROW and props.doing[item.id] == nil and ui.row { hug = true, shrink = false, ui.button { item.act, small = true, variant = if item.tone == "success" then "primary" else "outline", msg = { open = item.id } } },
			ui.row { width = 32, shrink = false, justify = "end", aside(item, props.doing) },
		},
	}
end

local function compact(line: any, props: Props): any
	local item, state = line.item, props.state
	local why, tone = data.why(item, props.doing)
	local wide = state.width >= NARROW
	return ui.row {
		key = data.key(item.id),
		class = "work-list-thin",
		height = THIN,
		align = "center",
		selected = item.id == state.selected,
		msg = { open = item.id },
		dot(tone),
		ui.row { width = if wide then 120 else 72, shrink = false, item.ref and ui.text { item.ref, class = "work-list-ref", truncate = true } },
		ui.row { grow = true, gap = "small", align = "center", style = { clip = true }, ui.text { item.title, weight = "medium", truncate = true }, item.more and small(`+{item.more}`) },
		wide and ui.row { width = math.floor(state.width * 0.3), shrink = false, style = { clip = true }, why and small(why, if tone == "danger" then "danger" else nil) },
		ui.row { width = 32, shrink = false, justify = "end", aside(item, props.doing) },
	}
end

return component {
	title = "Work List Rows",
	category = "Lists",
	icon = "list-checks",
	description = "The list of a `work-list`, in its comfortable and compact looks: counts that filter it, over rows in groups.",
	when = "Inside `work-list` only.",
	props = {
		["lines"] = "headings and items, as `work-list-data` gives them",
		["stages"] = "the filters and headings",
		["counts"] = "how many each has",
		["doing"] = "what a chat does for an item, by its id",
		["state"] = "the list's own state",
		["title"] = "what the list is",
		["note"] = "a few words after it",
		["refresh"] = "it has a refresh button",
		["busy"] = "it is being read again",
		["works"] = "an item can be handed to a chat",
		["empty"] = "what to say when no row passes the filters",
	},
	styles = {
		[".work-list-head"] = { gap = 8, padding = { 14, 18, 10, 18 } },
		[".work-list-tiles"] = { margin = { 0, 18, 6, 18 }, padding = 3, border = "all", border_color = "border", radius = 11, background = "card" },
		[".work-list-tile"] = { padding = { 8, 4 }, radius = 8 },
		[".work-list-tile:hover"] = { background = "list-hover" },
		[".work-list-tile:selected"] = { background = "accent/12" },
		[".work-list-number"] = { size = 20, weight = "semibold" },
		[".work-list-pills"] = { padding = { 0, 18, 10, 18 } },
		[".work-list-pill"] = { gap = 6, padding = { 3, 10 }, radius = 999, background = "secondary" },
		[".work-list-pill:hover"] = { background = "muted-foreground/25" },
		[".work-list-pill:selected"] = { background = "accent/20" },
		[".work-list-heading"] = { gap = 6, padding = { 6, 18, 0, 18 } },
		[".work-list-row"] = { gap = 12, padding = { 0, 14 }, background = "card" },
		[".work-list-row:hover"] = { background = "secondary" },
		[".work-list-row:selected"] = { background = "secondary" },
		[".work-list-thin"] = { gap = 10, padding = { 0, 10 }, margin = { 0, 8 }, radius = 6 },
		[".work-list-thin:hover"] = { background = "list-hover" },
		[".work-list-thin:selected"] = { background = "accent/14" },
		[".work-list-ref"] = { font = "mono", size = "small", color = "muted-foreground" },
		[".work-list-keys"] = { gap = 16, padding = { 8, 18 }, border = "top", border_color = "border" },
		[".work-list-find"] = { padding = { 0, 18, 10, 18 } },
	},
	example = { lines = {}, stages = {}, counts = {}, doing = {}, state = { width = 600 }, empty = "Nothing here" },

	build = function(props: Props)
		local state, lines = props.state, props.lines
		local thin = state.look == "compact"
		local picked = state.only ~= nil or (state.text or "") ~= ""
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "work-list-head",
				shrink = false,
				align = "center",
				props.title and ui.text { props.title, size = "large", weight = "semibold", truncate = true },
				props.note and small(props.note),
				ui.spacer(),
				picked and ui.button { "Show All", icon = "x", small = true, variant = "outline", msg = "all" },
				icon_button { icon = "search", size = "small", tooltip = "Find in these (/)", msg = "slash" },
				icon_button { icon = if thin then "rows-2" else "rows-3", size = "small", tooltip = if thin then "Comfortable view (C)" else "Compact view (C)", msg = "look" },
				props.refresh and icon_button { icon = "refresh-cw", size = "small", tooltip = if props.busy then "Reading…" else "Refresh (R)", disabled = props.busy, msg = "refresh" },
			},
			filters(props, thin or state.width < NARROW),
			state.finding and ui.row { class = "work-list-find", shrink = false, ui.input { id = "find", value = state.text or "", placeholder = "Find in these", change = "find", submit = "found", keys = { escape = "close" }, focus = true, grow = true } },
			if #lines == 0 then ui.column { grow = true, align = "center", justify = "center", small(props.empty or "Nothing here") }
				else ui.list {
					id = "work",
					count = #lines,
					grow = true,
					scroll_to = state.reveal,
					row_height = function(index: number): number
						return if lines[index].stage then HEADING elseif thin then THIN else ROW
					end,
					row = function(index: number)
						local line = lines[index]
						if not line then
							return nil
						elseif line.stage then
							return ui.row { key = `s-{data.key(line.stage.id)}`, class = "work-list-heading", height = HEADING, align = "center", ui.text { line.stage.title, size = "small", weight = "semibold" }, small(line.count) }
						end
						return if thin then compact(line, props) else comfortable(line, props)
					end,
				},
			thin and state.width >= NARROW and ui.row { class = "work-list-keys", shrink = false, align = "center", small "↑↓ move", small "⏎ open", small "/ find", props.works and small "w work on this" },
		}
	end,
}
