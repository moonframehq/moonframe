local threshold = use "threshold-line"
local slider = use "slider"
local metric = use "metric"

-- Each adjustment recomputes the entire forecast, in thousands of dollars.
local receipts = { 3, 8, 1, 1, 6, 0, 2, 9, 1, 4, 2, 7, 1 }

return mod<<any>> {
	tab = { title = "Cash forecast", icon = "wallet", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { outflow = 4, floor = 12 } end,
	update = function(state, msg)
		if msg.cost then state.outflow = msg.value
		elseif msg.floor then state.floor = msg.value end
	end,
	view = function(state)
		local balance, lowest, week = 24, math.huge, 0
		local points = {}
		for i, income in receipts do
			balance += income - state.outflow
			if balance < lowest then lowest, week = balance, i end
			table.insert(points, balance)
		end
		return ui.column { grow = true, scroll = true, padding = "large", gap = "large",
			ui.text { "13-week forecast · Demo", weight = "semibold", size = "title" },
			ui.text { "Starting cash $24k · Weekly receipts held constant", tone = "muted" },
			ui.row { gap = "large", metric { label = "Ending cash", value = `${balance}k` },
				metric { label = `Low in week {week}`, value = `${lowest}k` } },
			threshold { points = points, threshold = state.floor, label = `${state.floor}k`, breach = "below", width = 330, height = 100 },
			ui.text { if lowest < state.floor then `Shortfall of ${state.floor - lowest}k` else "Above or at the reserve throughout",
				tone = if lowest < state.floor then "danger" else "success" },
			slider { label = "Weekly spending", unit = "k", min = 1, max = 8, step = 1, width = 320, value = state.outflow, change = { cost = true } },
			slider { label = "Reserve", unit = "k", min = 0, max = 24, step = 1, width = 320, value = state.floor, change = { floor = true } },
		}
	end,
}
