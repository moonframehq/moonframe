local segmented = use "segmented"
local slider = use "slider"
local threshold = use "threshold-line"
local metric = use "metric"

local machines: { [string]: any } = {
	Build = { cpu = "42%", ram = "6.2 GB", latency = { 55, 49, 52, 102, 135, 94, 72 } },
	Staging = { cpu = "76%", ram = "12.8 GB", latency = { 70, 86, 104, 145, 124, 92, 115 } },
}

return mod<<any>> {
	tab = { title = "Service health", icon = "activity", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { machine = "Build", limit = 100, acknowledged = {} } end,
	update = function(state, msg)
		if msg.select then state.machine = msg.select
		elseif msg.limit then state.limit, state.acknowledged = msg.value, {}
		elseif msg.ack then
			local key = state.machine .. msg.ack
			state.acknowledged[key] = not state.acknowledged[key]
		end
	end,
	view = function(state)
		local vm = machines[state.machine]
		local rows: { any } = {}
		for hour, latency in vm.latency do
			if latency <= state.limit then continue end
			local seen = state.acknowledged[state.machine .. hour]
			table.insert(rows, ui.row { align = "center",
				ui.text { `{hour + 8}:00 · {latency} ms`, tone = if seen then "muted" else "danger" },
				ui.spacer(), ui.button { if seen then "Reopen" else "Acknowledge", small = true, msg = { ack = hour } },
			})
		end
		return ui.column { padding = "large", grow = true, scroll = true, gap = "large",
			ui.text { "Virtual machines · Demo snapshot", size = "title", weight = "semibold" },
			segmented { selected = state.machine, options = { { label = "Build" }, { label = "Staging" } } },
			ui.row { gap = "large", metric { label = "CPU", value = vm.cpu }, metric { label = "Memory", value = vm.ram } },
			threshold { points = vm.latency, breach = "above", threshold = state.limit, label = `{state.limit} ms`, width = 320, height = 90 },
			slider { label = "Latency alert", min = 50, max = 160, step = 5, unit = " ms", width = 320, value = state.limit, change = { limit = true } },
			ui.text { `{#rows} breaches`, weight = "semibold" },
			table.unpack(rows),
		}
	end,
}
