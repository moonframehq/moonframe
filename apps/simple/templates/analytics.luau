local chart = use "bar-chart"
local metric = use "metric"
local segmented = use "segmented"

local series: { [string]: { number } } = {
	Subscribers = { 50, 78, 82, 68, 105, 128 },
	Leads = { 8, 12, 14, 10, 16, 22 },
	Revenue = { 480, 730, 850, 525, 1130, 1270 },
}
local months = { "Jan", "Feb", "Mar", "Apr", "May", "Jun" }

return mod<<any>> {
	tab = { title = "Growth", icon = "chart-column", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { select = "Subscribers", quarter = "Q2" } end,
	update = function(state, msg)
		if msg.select then state.select = msg.select
		elseif msg.quarter then state.quarter = msg.quarter end
	end,
	view = function(state)
		local start = if state.quarter == "Q1" then 1 else 4
		local values = series[state.select]
		local buckets, total, best = {}, 0, start
		for i = start, start + 2 do
			total += values[i]
			if values[i] > values[best] then best = i end
			table.insert(buckets, { label = months[i], values = { values[i] } })
		end
		local unit = if state.select == "Revenue" then "$" else ""
		return ui.column { grow = true, scroll = true, padding = "large", gap = "large",
			ui.row { align = "center",
				ui.text { "Newsletter growth · Demo", size = "title", weight = "semibold" }, ui.spacer(),
				segmented { selected = state.quarter, event = "quarter", options = { { label = "Q1" }, { label = "Q2" } } },
			},
			segmented { selected = state.select, options = { { label = "Subscribers" }, { label = "Leads" }, { label = "Revenue" } } },
			ui.row { gap = "large", metric { label = `{state.quarter} total`, value = unit .. total },
				metric { label = "Best month", value = months[best], note = `{unit}{values[best]}` } },
			chart { series = { { name = state.select, tone = "c1" } }, buckets = buckets, height = 180, axis = true },
		}
	end,
}
