-- The chart for a field shows alternatives for that field. All the other
-- filters still apply. The summary and table use the full intersection.
local bar_chart = use "bar-chart"
local meter = use "meter"
local metric = use "metric"
local table_view = use "table"
local data: any = use "dashboard-data" {}
local grid: any = use "dashboard-grid" {}

type Row = { [string]: any }
type Bucket = { key: any, value: number?, count: number }
type Model = {
	rows: { Row }, fields: { string }, where: Row,
	by: string, split: string?, measure: string?, op: string, label: string,
	groups: { Bucket }, compare: { Bucket },
}

local function display(value: any): string
	if value == nil or value == "" then
		return "(blank)"
	end
	return tostring(value)
end

local function figure(value: number?): string
	if not value then
		return "—"
	end
	return string.format("%.10g", value)
end

local function summary(model: Model, total: number): Element
	local result = data.reduce(model.rows, model.measure, model.op)
	local note = if model.op == "count" then `of {total} source rows` else `{result.numbers} numeric values`
	local distinct = 0
	for _, item in model.groups do
		if model.where[model.by] == nil or model.where[model.by] == item.key then
			distinct += 1
		end
	end
	return ui.row {
		wrap = true, align = "start", style = { gap = 28 },
		metric { label = model.label, value = figure(result.value), note = note, size = "hero" },
		model.op ~= "count" and metric { label = "Rows", value = tostring(#model.rows), note = `of {total} source rows` },
		metric { label = `Distinct {model.by}`, value = tostring(distinct) },
	}
end

local function range(state: any, name: string, total: number, size: number): (number, number, Element?)
	local pages = math.ceil(total / size)
	local page = math.clamp(state.pages[name] or 1, 1, math.max(pages, 1))
	local first, last = (page - 1) * size + 1, math.min(page * size, total)
	if pages <= 1 then
		return first, last, nil
	end
	return first, last, ui.row {
		align = "center", gap = "small",
		ui.text { `{first}–{last} of {total}`, size = "small", tone = "muted" },
		ui.spacer(),
		ui.button {
			icon = "chevron-left", small = true, variant = "ghost", disabled = page == 1,
			tooltip = `Previous {name}`, msg = { page = page - 1, card = name },
		},
		ui.button {
			icon = "chevron-right", small = true, variant = "ghost", disabled = page == pages,
			tooltip = `Next {name}`, msg = { page = page + 1, card = name },
		},
	}
end

local function chart(model: Model, state: any, name: string, field: string, groups: { Bucket }): Element
	local first, last, pages = range(state, name, #groups, 5)
	local selected = model.where[field]
	local scale = 0
	local signed = false
	for _, group in groups do
		local n = group.value or 0
		scale = math.max(scale, math.abs(n))
		signed = signed or n < 0
	end
	-- Vertical stacks clip negative values. Show magnitude bars with signed
	-- labels for those snapshots. Keep the same scale across every page.
	local vertical = name == "groups" and not signed
	local buckets = {}
	local labels: { Element } = {}
	for i = first, last do
		local item = groups[i]
		local label = display(item.key)
		local value = figure(item.value)
		local msg = { facet = field, value = item.key }
		local tip = `{field} · {label} · {value}`
		local dim = selected ~= nil and selected ~= item.key
		if vertical then
			table.insert(buckets, { tooltip = tip, values = { item.value or 0 }, dim = dim, msg = msg })
		end
		table.insert(labels, ui.row {
			class = "dashboard-bucket", align = "center", gap = "small",
			msg = msg, tooltip = tip, selected = selected == item.key,
			grow = vertical, width = if vertical then 0 else nil,
			if vertical then ui.column {
				align = "center", grow = true, gap = "none",
				ui.text { label, size = "small", truncate = true, tone = if dim then "muted" else nil },
				ui.text { value, size = "small", weight = "medium", truncate = true },
			} else ui.row {
				grow = true, align = "center",
				ui.row { width = 0, grow = true, ui.text { label, truncate = true, size = "small" } },
				meter { value = if scale > 0 then math.abs(item.value or 0) / scale else 0, width = 80, percent = false, warn = 1 },
				ui.row { width = 76, justify = "end", ui.text { value, size = "small", style = { font = "mono" }, truncate = true } },
			},
		})
	end
	return ui.column {
		gap = "small",
		ui.text { model.label .. (if signed then " · bars show magnitude" else ""), size = "small", tone = "muted" },
		vertical and bar_chart {
			buckets = buckets, max = scale, grow = true, height = 96, gap = 4,
			series = { { name = model.label, tone = "c1" } },
		},
		if vertical then ui.row { style = { gap = 4 }, table.unpack(labels) }
			else ui.column { gap = "small", table.unpack(labels) },
		pages,
	}
end

-- Decorate just the sort column. Source order breaks ties, including missing
-- cells. Never sort props or the filtered array that feeds the charts.
local function sorted(rows: { Row }, field: string, descending: boolean): { Row }
	local order, numbers, texts = {}, {}, {}
	for i, row in rows do
		order[i] = i
		numbers[i] = data.number(row[field])
		texts[i] = string.lower(tostring(data.key(row[field])))
	end
	table.sort(order, function(i, j)
		local a, b = numbers[i], numbers[j]
		if a ~= nil and b ~= nil then
			if a == b then
				return i < j
			end
			return if descending then a > b else a < b
		end
		if a ~= nil or b ~= nil then
			return a ~= nil
		end
		if texts[i] == texts[j] then
			return i < j
		end
		return if descending then texts[i] > texts[j] else texts[i] < texts[j]
	end)
	local out = {}
	for i, index in order do
		out[i] = rows[index]
	end
	return out
end

local function records(model: Model, state: any): Element
	local rows = model.rows
	if state.sort and table.find(model.fields, state.sort) then
		rows = ui.memo("sorted", { rows, state.sort, state.descending }, function()
			return sorted(rows, state.sort, state.descending)
		end)
	end
	local first, last, pages = range(state, "rows", #rows, 10)
	local columns = {}
	for _, field in model.fields do
		-- Reserve id, key and msg for the shared table component.
		table.insert(columns, { key = "v" .. field, title = field, mono = field == model.measure })
	end
	local cells = {}
	for i = first, last do
		local row = rows[i]
		local cell: Row = { id = i, msg = { facet = model.by, value = data.key(row[model.by]) } }
		for _, field in model.fields do
			cell["v" .. field] = display(row[field])
		end
		table.insert(cells, cell)
	end
	return ui.column {
		gap = "small",
		ui.text { `Click a row to filter by {model.by}`, size = "small", tone = "muted" },
		ui.row {
			scroll = "x",
			ui.column {
				width = math.max(240, #columns * 120), grow = true, shrink = false,
				table_view {
					columns = columns, rows = cells, zebra = true,
					sort = state.sort and ("v" .. state.sort), descending = state.descending,
				},
			},
		},
		pages,
	}
end

return component {
	title = "Dashboard Cards",
	category = "Simple",
	icon = "chart-column",
	description = "Linked totals, charts and paginated source rows for data-dashboard.",
	when = "Internal to data-dashboard.",
	props = {},
	styles = {
		[".dashboard-bucket"] = { radius = 6, padding = { 5, 4 } },
		[".dashboard-bucket:hover"] = { background = "list-hover" },
		[".dashboard-bucket:selected"] = { background = "accent/12", color = "accent" },
	},
	example = { preview = true },
	build = function(props: any)
		if props.preview then
			return ui.text "Dashboard cards"
		end
		local model: Model = props.model
		local state = props.state
		-- Moving or resizing cards changes their frames, not their contents.
		local function breakdown(name: string, field: string, groups: { Bucket })
			local body = ui.memo(name, { model, state.pages[name] or 1 }, function()
				return chart(model, state, name, field, groups)
			end)
			return { title = `By {field}`, body = body }
		end
		local totals = ui.memo("summary", { model }, function()
			return summary(model, props.total)
		end)
		local rows = ui.memo("rows", { model, state.pages.rows or 1, state.sort or "", state.descending }, function()
			return records(model, state)
		end)
		local cards = {
			summary = { title = "Summary", body = totals },
			groups = breakdown("groups", model.by, model.groups),
			rows = { title = "Rows", body = rows },
			compare = if model.split then breakdown("compare", model.split, model.compare) else nil,
		}
		return grid.draw(props.id, state, cards)
	end,
}
