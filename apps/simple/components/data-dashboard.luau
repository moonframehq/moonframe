-- One current snapshot, supplied by a window. Only choices and layout live
-- here. Memo dependencies use immutable props and replace-on-edit filters.
local dashboard_cards = use "dashboard-cards"
local dropdown = use "dropdown"
local search_field = use "search-field"
local data: any = use "dashboard-data" {}
local grid: any = use "dashboard-grid" {}

type Row = { [string]: any }
type Props = {
	id: string,
	title: string?,
	rows: { Row }?,
	fields: { string }?,
	group_by: string?,
	split_by: string?,
	measure: string?,
	aggregate: string?,
	source: string?,
	updated: string?,
	stale: boolean?,
	loading: boolean?,
	error: string?,
}
type State = {
	layout: any, undo: any, over: string?, narrow: boolean?,
	group_by: string?, split_by: string?, measure: string?, aggregate: string?,
	open: string?, where: Row, query: string, pages: { [string]: number },
	sort: string?, descending: boolean,
}
type Schema = { fields: { string }, measures: { string }, problem: string? }
local OPERATIONS = {
	{ id = "count", label = "Count" },
	{ id = "sum", label = "Sum" },
	{ id = "avg", label = "Average" },
	{ id = "min", label = "Minimum" },
	{ id = "max", label = "Maximum" },
}

local function schema(props: Props): Schema
	local fields: { string } = {}
	local measures: { string } = {}
	local seen, numeric = {}, {}
	local function problem(text: string): Schema
		return { fields = {}, measures = {}, problem = text }
	end
	if props.fields then
		for _, name in props.fields do
			if type(name) ~= "string" or name == "" or seen[name] then
				return problem("Use unique, nonempty field names.")
			end
			seen[name] = true
			table.insert(fields, name)
		end
	end
	for i, row in props.rows or {} do
		if type(i) ~= "number" or type(row) ~= "table" then
			return problem("Supply a list of records.")
		end
		for name, value in row do
			if props.fields and not seen[name] then
				continue
			end
			if type(name) ~= "string" or name == "" or type(value) == "table" then
				return problem("Use flat records with named fields.")
			end
			if not seen[name] then
				seen[name] = true
				table.insert(fields, name)
			end
			if not numeric[name] and data.number(value) ~= nil then
				numeric[name] = true
			end
		end
	end
	if #fields == 0 then
		return problem("No fields to display.")
	end
	if #fields > 32 then
		return problem("Choose up to 32 columns with fields.")
	end
	if not props.fields then
		table.sort(fields)
	end
	for _, name in fields do
		if numeric[name] then
			table.insert(measures, name)
		end
	end
	return { fields = fields, measures = measures }
end

local function choose(options: { string }, picked: string?, default: string?): string?
	if picked and table.find(options, picked) then
		return picked
	end
	if default and table.find(options, default) then
		return default
	end
	return nil
end

local function dimension(fields: { string }, measure: string?, other: string?): string?
	local first: string? = nil
	for _, field in fields do
		if field == other then
			continue
		end
		first = first or field
		if field ~= measure and field ~= "id" then
			return field
		end
	end
	return first
end

local function model_of(props: Props, state: State, spec: Schema): any
	local rows = props.rows or {}
	local fields = spec.fields
	-- A refresh with only blanks should not silently sum a different column.
	local measure = choose(fields, state.measure, props.measure)
	if not measure then
		for _, name in spec.measures do
			if string.lower(name) ~= "id" then
				measure = name
				break
			end
		end
	end
	local default = if measure then "sum" else "count"
	measure = measure or spec.measures[1]
	local by = choose(fields, state.group_by, props.group_by) or dimension(fields, measure, nil) :: string
	local split = choose(fields, state.split_by, props.split_by)
	if not split or split == by then
		split = dimension(fields, measure, by)
	end
	local requested = if measure then (state.aggregate or props.aggregate or default) else "count"
	local operation = OPERATIONS[1]
	for _, entry in OPERATIONS do
		if requested == entry.id then
			operation = entry
			break
		end
	end
	local op = operation.id
	local label = if op == "count" then operation.label else `{operation.label} of {measure}`
	local searched = if state.query == "" then rows else data.filter(rows, nil, state.query, fields)
	local where: Row = { [by] = state.where[by] }
	if split then
		where[split] = state.where[split]
	end
	local function matching(ignore: string?): { Row }
		if (by == ignore or where[by] == nil) and (not split or split == ignore or where[split] == nil) then
			return searched
		end
		if not ignore then
			return data.filter(searched, where)
		end
		local rest = table.clone(where)
		rest[ignore] = nil
		return data.filter(searched, rest)
	end
	return {
		fields = fields, by = by, split = split, measure = measure, op = op, label = label,
		where = where, rows = matching(nil), operation = operation.label,
		groups = data.group(matching(by), by, measure, op),
		compare = if split then data.group(matching(split), split, measure, op) else {},
	}
end

local function init(previous: State?, _props: Props): State
	if previous then
		previous.open, previous.over, previous.narrow = nil, nil, nil
		return previous
	end
	return { layout = grid.initial(), query = "", where = {}, pages = {}, descending = false }
end

local function update(state: State, msg: any, props: Props): State
	if msg == "dismiss" then
		state.open = nil
	elseif msg == "clear" or msg == "escape" then
		state.query, state.pages = "", {}
		if msg == "clear" then
			state.where = {}
		end
	elseif type(msg) ~= "table" then
		grid.update(state, msg, props.id)
	elseif msg.measured then
		state.narrow = msg.width < 680
	elseif msg.open then
		state.open = if state.open == msg.open then nil else msg.open
	elseif msg.pick and state.open then
		if state.open == "group_by" then
			state.group_by = msg.pick
			state.split_by = if msg.pick == msg.split then msg.by else msg.split
		elseif state.open == "split_by" then
			state.split_by = msg.pick
			state.group_by = if msg.pick == msg.by then msg.split else msg.by
		elseif state.open == "aggregate" then
			state.aggregate = msg.pick
		elseif state.open == "measure" then
			state.measure = msg.pick
		end
		if msg.by then
			local kept: Row = {}
			for field, value in state.where do
				if field == state.group_by or field == state.split_by then
					kept[field] = value
				end
			end
			state.where = kept
		end
		state.open, state.pages = nil, {}
	elseif msg.search then
		state.query, state.pages = msg.value, {}
	elseif msg.facet then
		local filters = table.clone(state.where)
		filters[msg.facet] = if filters[msg.facet] == msg.value then nil else msg.value
		state.where, state.pages = filters, {}
	elseif msg.sort then
		local field = string.sub(msg.sort, 2)
		state.descending = state.sort == field and not state.descending
		state.sort, state.pages.rows = field, 1
	elseif msg.page then
		state.pages[msg.card] = msg.page
	else
		grid.update(state, msg, props.id)
	end
	return state
end

local function options(fields: { string }, model: any?): { any }
	local items = {}
	for _, field in fields do
		-- The inferred dimensions travel with the pick so choosing the
		-- other dimension swaps them without another scan of the rows.
		local msg = if model then { pick = field, by = model.by, split = model.split } else nil
		table.insert(items, { id = field, label = field, msg = msg })
	end
	return items
end

local function controls(state: State, spec: Schema, model: any, total: number): Element
	local function choose_field(name: string, label: string, value: string): Element
		-- A closed menu only needs its selected label. Avoid building option
		-- rows for every field on every keystroke.
		local items = {}
		if state.open == name then
			if name == "aggregate" then
				items = OPERATIONS
			elseif name == "measure" then
				items = options(spec.measures)
				if not table.find(spec.measures, value) then
					table.insert(items, { id = value, label = value })
				end
			else
				items = options(spec.fields, model)
			end
		end
		return dropdown {
			options = items, selected = value, label = label, max_height = 280,
			value = if name == "aggregate" then model.operation else value,
			open = state.open == name, toggle = { open = name }, dismiss = "dismiss",
		}
	end
	local chips: { Element } = {}
	for _, field in { model.by, model.split } do
		local value = model.where[field]
		if value ~= nil then
			local text = if value == "" then "(blank)" else tostring(value)
			table.insert(chips, ui.button {
				`{field} = {text}`, icon = "x", small = true, variant = "outline",
				msg = { facet = field, value = value },
			})
		end
	end
	return ui.column {
		shrink = false, gap = "small",
		ui.row {
			align = "center", wrap = true, gap = "small",
			choose_field("group_by", "Group", model.by),
			model.split and choose_field("split_by", "Compare", model.split),
			model.measure and choose_field("aggregate", "Show", model.op),
			model.measure and choose_field("measure", "Value", model.measure),
		},
		ui.row {
			align = "center", gap = "small",
			search_field {
				id = "search", placeholder = "Filter rows", icon = true, grow = true,
				value = state.query, change = { search = true }, cancel = "escape",
			},
			ui.text { `{#model.rows} of {total} rows`, size = "small", tone = "muted" },
			(#chips > 0 or state.query ~= "") and ui.button { "Clear all", small = true, variant = "ghost", msg = "clear" },
		},
		#chips > 0 and ui.row { wrap = true, gap = "small", table.unpack(chips) },
	}
end

local function build(props: Props, state: State): Element
	local total = if props.rows then #props.rows else 0
	local spec = ui.memo("schema", { props }, function() return schema(props) end)
	local filters, body
	if total == 0 or spec.problem then
		local empty = if props.error then "Source unavailable" elseif props.loading then "Loading rows…"
			elseif total == 0 then "No source rows" else spec.problem
		body = ui.text { empty or "", tone = "muted" }
	else
		local model = ui.memo("model", {
			props, state.where, state.query, state.group_by or "", state.split_by or "",
			state.measure or "", state.aggregate or "",
		}, function() return model_of(props, state, spec) end)
		filters = controls(state, spec, model, total)
		body = if #model.rows == 0 then ui.text { "No matching rows", tone = "muted" }
			else dashboard_cards { id = props.id, total = total, model = model, state = state }
	end
	return ui.column {
		grow = true, scroll = "y", style = { padding = 14, gap = 12 },
		ui.row {
			shrink = false, align = "center",
			ui.text { props.title or "Dashboard", size = "title", weight = "semibold", truncate = true },
			ui.spacer(),
			state.undo and ui.button { "Undo layout", icon = "undo-2", small = true, variant = "ghost", msg = "undo" },
		},
		ui.row {
			shrink = false, align = "center", gap = "small", wrap = true,
			ui.text { props.source or "Window data", size = "small", weight = "medium" },
			ui.text { if props.updated then `Updated {props.updated}` else "Update time unknown", size = "small", tone = "muted" },
			props.stale and ui.text { "Stale", tone = "warning", size = "small" },
			props.loading and total > 0 and ui.text { "Refreshing…", tone = "muted", size = "small" },
		},
		props.error and ui.text {
			if total > 0 then `Showing last snapshot · {props.error}` else props.error,
			tone = "danger", size = "small",
		},
		filters,
		body,
		ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
	}
end

return component {
	title = "Data Dashboard",
	category = "Simple",
	icon = "layout-dashboard",
	description = "A rearrangeable dashboard of metrics, linked charts and a sortable table from one snapshot of rows.",
	when = "Mount in a growing Simple window. Pass fresh rows on each source update. The same parent and id keep layout, field choices and filters.",
	props = {
		["id"] = "stable dashboard instance name",
		["title"] = "heading (default Dashboard)",
		["rows"] = "current list of flat records with string keys and text, number or boolean values. Keep snapshots small enough for component props.",
		["fields"] = "ordered list of up to 32 unique field names for display, search and analysis. Defaults to all fields alphabetically",
		["group_by"] = "initial primary field. A table row toggles its group",
		["split_by"] = "initial second field. Both charts show available choices given the other filters. Distinct fields are inferred when omitted",
		["measure"] = "initial value field (default first with numeric data except id). Numeric strings count as numbers",
		["aggregate"] = "initial count, sum, avg, min or max. Default sum for a measure, otherwise row count, including numeric ids alone. Numeric operations skip missing or nonnumeric cells",
		["source"] = "source label (default Window data)",
		["updated"] = "display-ready time of the last successful snapshot. No clock or polling",
		["stale"] = "mark this snapshot stale",
		["loading"] = "show loading, or refreshing alongside existing rows",
		["error"] = "source error text. Supply last successful rows too to keep them visible",
	},
	usage = [[local dashboard = use "data-dashboard"
return mod {
	view = function()
		return dashboard {
			id = "sales", title = "Sales", source = "Orders", updated = "10:45",
			fields = { "region", "team", "amount" }, group_by = "region", split_by = "team",
			measure = "amount", aggregate = "sum",
			rows = {
				{ region = "East", team = "A", amount = 12 },
				{ region = "West", team = "B", amount = 8 },
			},
		}
	end,
}
-- Replace rows and updated on refresh. Pass loading, stale (booleans) or
-- error (text) when appropriate. For pasted CSV use this in the window:
-- local data: any = use "dashboard-data" {}
-- local rows, errorText, fields = data.csv(text)
-- return dashboard { id = "csv", rows = rows, fields = fields, error = errorText }]],
	example = {
		id = "sales", title = "Sales", source = "Orders", updated = "10:45",
		fields = { "region", "team", "amount" }, group_by = "region", split_by = "team",
		measure = "amount", aggregate = "sum",
		rows = {
			{ region = "East", team = "A", amount = 12 },
			{ region = "West", team = "B", amount = 8 },
			{ region = "East", team = "B", amount = 6 },
		},
	},
	init = init, update = update,
	build = function(props: Props, state: State)
		return build(props, state)
	end,
}
