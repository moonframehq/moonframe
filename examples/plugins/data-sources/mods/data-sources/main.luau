-- A private browser. Only the guarded mod talks to the provider. Draw the
-- cells directly, without handing them to a component from another package.
-- Page contents, file names and search terms stay outside saved mod state.
local page: any = nil
local draft, applied, pending = "", "", ""
local problem: string? = nil
local PROVIDER = "provider:data_sources"
local FIRST = 25

type State = {
	busy: boolean,
	picking: boolean,
	changing: boolean,
	chart: number?,
	revision: number,
}

local function request(state: State, msg: any): (State, { any })
	state.busy = true
	state.changing = msg.action ~= "page" or msg.table ~= page.table
	problem = nil
	pending = msg.filter or ""
	return state, { { to = PROVIDER, msg = msg } }
end

local function query(state: State, offset: number, projection: { number }?, filter: string?, limit: number?): (State, { any })
	return request(state, {
		action = "page", table = page.table, projection = projection or page.projection,
		offset = offset, limit = limit or page.limit, filter = filter or applied,
	})
end

local function update(state: State, msg: any): (State, { any }?)
	if type(msg) == "table" and msg.topic == "app/turned-on" then
		return state, { { to = "app:show", msg = { text = "Choose a CSV or SQLite file to explore it here. Your file stays on this computer." } } }
	end
	if state.picking then
		if type(msg) == "table" and msg.picked then
			state.picking = false
			if msg.paths and msg.paths[1] then
				return request(state, { action = "open", path = msg.paths[1] })
			end
		end
		return state, nil
	end
	if state.busy then
		if type(msg) ~= "table" then
			return state, nil
		end
		if msg.problem then
			problem = msg.problem
		elseif msg.closed then
			page, applied, draft, pending, problem, state.chart = nil, "", "", "", nil, nil
		elseif msg.page then
			page, applied, draft = msg.page, pending, pending
			if state.changing or state.chart and not table.find(page.projection, state.chart) then
				state.chart = nil
			end
		else
			return state, nil
		end
		state.busy, state.changing = false, false
		state.revision += 1
		return state, nil
	end
	if msg == "pick" then
		state.picking = true
		return state, { { to = "app:pick", msg = {
			kind = "open", prompt = "Open CSV or SQLite", reply = { picked = true },
		} } }
	end
	if not page then
		return state, nil
	end
	if msg == "close" or msg == "refresh" then
		return request(state, { action = msg })
	elseif msg == "next" and page.more then
		return query(state, page.offset + page.limit)
	elseif msg == "previous" and page.offset > 0 then
		return query(state, math.max(0, page.offset - page.limit))
	elseif msg == "apply" then
		return query(state, 0, nil, draft)
	elseif msg == "clear" then
		return query(state, 0, nil, "")
	elseif msg == "table" then
		state.chart = nil
	elseif type(msg) == "table" then
		if msg.edit then
			draft = msg.value
			state.revision += 1
		elseif msg.submit then
			return query(state, 0, nil, msg.value or draft)
		elseif msg.source then
			return request(state, { action = "page", table = msg.source, limit = page.limit, offset = 0 })
		elseif msg.limit then
			return query(state, 0, nil, nil, msg.limit)
		elseif msg.chart then
			state.chart = msg.chart
		elseif msg.toggle then
			local selected: { number } = table.clone(page.projection)
			local at = table.find(selected, msg.toggle)
			if at and #selected > 1 then
				table.remove(selected, at)
			elseif not at and #selected < 16 then
				table.insert(selected, msg.toggle)
			else
				problem = "Keep 1 to 16 columns selected."
				state.revision += 1
				return state, nil
			end
			return query(state, 0, selected)
		end
	end
	return state, nil
end

local function cell(text: string, header: boolean): Element
	return ui.row {
		width = 154, shrink = false, tooltip = text,
		ui.text { text, truncate = true, size = "small", weight = if header then "semibold" else "normal" },
	}
end

local function grid(): Element
	local rows: { Element } = {}
	local headers: { Element } = {}
	local width = 18 + 164 * #page.projection
	for _, id in page.projection do
		table.insert(headers, cell(page.columns[id], true))
	end
	table.insert(rows, ui.row { class = "ds-header", width = width, shrink = false, table.unpack(headers) })
	for n, row in page.rows do
		local cells: { Element } = {}
		for _, value in row do
			table.insert(cells, cell(value, false))
		end
		table.insert(rows, ui.row {
			class = if n % 2 == 0 then "ds-stripe" else "ds-row",
			width = width, shrink = false, table.unpack(cells),
		})
	end
	return ui.column { grow = true, scroll = "both", gap = "none", table.unpack(rows) }
end

-- Numeric values use a common zero and opposite directions for negatives.
-- For a text column, compare counts of each distinct value on this page.
local function chart(id: number): Element
	local index = table.find(page.projection, id) or 1
	local numeric = true
	local labels: { string } = {}
	local values: { number } = {}
	local max = 0
	for i, row in page.rows do
		local n = tonumber(row[index])
		if not n or n ~= n or math.abs(n) == math.huge then
			numeric = false
			break
		end
		table.insert(labels, if index == 1 then `Row {page.offset + i}` else row[1])
		table.insert(values, n)
		max = math.max(max, math.abs(n))
	end
	if not numeric then
		labels, values, max = {}, {}, 0
		local seen: { [string]: number } = {}
		for _, row in page.rows do
			local label = row[index]
			if not seen[label] then
				table.insert(labels, label)
				seen[label] = #labels
				table.insert(values, 0)
			end
			local i = seen[label]
			values[i] += 1
			max = math.max(max, values[i])
		end
	end
	local bars: { Element } = {}
	for i, value in values do
		local span = if max > 0 then math.abs(value) / max * 140 else 0
		table.insert(bars, ui.row {
			class = "ds-row", shrink = false, width = 552, align = "center",
			cell(if labels[i] == "" then "(empty)" else labels[i], false),
			ui.row {
				width = 280, gap = "none", align = "center", shrink = false,
				ui.row { width = 140, justify = "end", value < 0 and ui.row { class = "ds-down", width = span, height = 14 } },
				ui.row { width = 140, value > 0 and ui.row { class = "ds-up", width = span, height = 14 } },
			},
			ui.text { tostring(value), size = "small", truncate = true },
		})
	end
	return ui.column {
		grow = true, scroll = "both", gap = "none",
		ui.row { class = "ds-header", width = 552, ui.text {
			`{page.columns[id]} · {if numeric then "Values" else "Counts"} on this page`, weight = "semibold", truncate = true,
		} },
		table.unpack(bars),
	}
end

local function choice(label: string, active: boolean, msg: any): Element
	return ui.row {
		class = "ds-choice", selected = active, msg = msg, shrink = false, tooltip = label, max_width = 200,
		ui.text { label, size = "small", truncate = true, weight = if active then "semibold" else "normal" },
	}
end

local function browser(state: State): Element
	local tables: { Element } = {}
	local columns: { Element } = {}
	local views: { Element } = { choice("Table", state.chart == nil, "table") }
	for i, name in page.tables do
		table.insert(tables, choice(name, page.table == i, { source = i }))
	end
	for i, name in page.columns do
		local active = table.find(page.projection, i) ~= nil
		table.insert(columns, choice(if active then `✓  {name}` else name, active, { toggle = i }))
	end
	for _, id in page.projection do
		table.insert(views, choice(page.columns[id], state.chart == id, { chart = id }))
	end
	local sizes: { Element } = {}
	for _, n in { 10, FIRST, 50 } do
		table.insert(sizes, choice(tostring(n), page.limit == n, { limit = n }))
	end
	local count = #page.rows
	return ui.column {
		grow = true, gap = "small",
		ui.row { align = "center", ui.text { "Tables", tone = "muted", size = "small" }, ui.row { scroll = "x", grow = true, table.unpack(tables) } },
		ui.row { align = "center", ui.text { "Columns", tone = "muted", size = "small" }, ui.row { scroll = "x", grow = true, table.unpack(columns) } },
		ui.row {
			align = "center", gap = "small",
			ui.input { id = "filter", grow = true, placeholder = "Filter selected columns", value = draft, change = { edit = true }, submit = { submit = true } },
			ui.button { "Filter", variant = "outline", small = true, msg = "apply", disabled = state.busy },
			(applied ~= "" or draft ~= "") and ui.button { "Clear", variant = "ghost", small = true, msg = "clear" },
		},
		ui.row { align = "center", ui.text { "Chart by", size = "small", tone = "muted" }, ui.row { scroll = "x", grow = true, table.unpack(views) } },
		if count == 0 then ui.column { grow = true, align = "center", justify = "center", ui.text { "No matching rows", tone = "muted" } }
			elseif state.chart then chart(state.chart) else grid(),
		ui.row {
			align = "center", wrap = true, gap = "small",
			ui.text { if count == 0 then "0 rows" else `Rows {page.offset + 1}–{page.offset + count}`, size = "small", tone = "muted" },
			page.capped and ui.text { "Page limit reached", tone = "warning", size = "small" },
			ui.spacer(),
			ui.row { gap = "none", table.unpack(sizes) },
			ui.button { "Previous", variant = "outline", small = true, msg = "previous", disabled = page.offset == 0 or state.busy },
			ui.button { "Next", variant = "outline", small = true, msg = "next", disabled = not page.more or state.busy },
		},
	}
end

return mod<<State>> {
	region = "activity",
	tab = { title = "Data Sources", icon = "database" },
	guarded = true,
	subscribe = { "app/turned-on" },
	styles = {
		[".ds-choice"] = { padding = { 5, 9 }, radius = 6, color = "muted-foreground" },
		[".ds-choice:hover"] = { background = "list-hover" },
		[".ds-choice:selected"] = { background = "accent/12", color = "foreground" },
		[".ds-header"] = { padding = { 9, 10 }, gap = 10, background = "muted-foreground/10", border = "bottom", border_color = "border" },
		[".ds-row"] = { padding = { 7, 10 }, gap = 10 },
		[".ds-stripe"] = { padding = { 7, 10 }, gap = 10, background = "muted-foreground/5" },
		[".ds-down"] = { radius = 3, background = "danger" },
		[".ds-up"] = { radius = 3, background = "accent" },
	},
	init = function(): State
		return { busy = false, picking = false, changing = false, revision = 0 }
	end,
	update = update,
	view = function(state: State)
		return ui.column {
			grow = true, padding = "large", gap = "normal",
			ui.row {
				align = "center", wrap = true, gap = "small",
				ui.icon { name = "database", tone = "muted" },
				ui.text { if page then page.file else "Data Sources", weight = "semibold", truncate = true },
				ui.spacer(),
				state.busy and ui.text { "Reading…", tone = "muted", size = "small" },
				page and ui.button { "Refresh", icon = "rotate-cw", variant = "outline", small = true, msg = "refresh", disabled = state.busy },
				page and ui.button { "Choose file", variant = "outline", small = true, msg = "pick", disabled = state.busy },
				page and ui.button { "Close", variant = "ghost", small = true, msg = "close", disabled = state.busy },
			},
			problem and ui.text { problem, wrap = true, tone = "warning" },
			if page then browser(state) else ui.column {
				grow = true, align = "center", justify = "center", gap = "normal",
				ui.icon { name = "table", size = "large", tone = "muted" },
				ui.text { "Explore a local file", weight = "semibold", size = "large" },
				ui.text { "Choose a CSV with headers or a standalone SQLite database up to 32 MiB.", wrap = true, tone = "muted" },
				ui.button { "Choose file", icon = "folder-open", variant = "primary", msg = "pick", disabled = state.busy or state.picking },
				ui.text { "Read-only · Your data stays on this computer", size = "small", tone = "muted" },
			},
		}
	end,
}
