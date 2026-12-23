local slider = use "slider"
local trip_map = use "trip-map"

local TITLE = "Big Sur weekend"
local STOPS = {
	{ name = "San Francisco", lat = 37.7749, lon = -122.4194, note = "Start, Saturday morning" },
	{ name = "Santa Cruz", lat = 36.9741, lon = -122.0308, place = "Santa Cruz", note = "Lunch, and a walk by the sea" },
	{ name = "Monterey", lat = 36.6002, lon = -121.8947, place = "Monterey", note = "Saturday night, by the harbor" },
	{ name = "Bixby Bridge", lat = 36.3714, lon = -121.9019, place = "Bixby Bridge", note = "Stop for the view" },
	{ name = "Big Sur", lat = 36.2704, lon = -121.8081, place = "Big Sur", note = "A slow Sunday" },
}
local BUDGET = false
local PEOPLE = 2
local NIGHTS = 1

local function budget(state)
	local costs = {
		{ "Hotel", 220 * state.nights },
		{ "Food", 60 * state.people * (state.nights + 1) },
		{ "Gas", 65 },
		{ "Parking", 20 },
	}
	local rows, total = {}, 0
	for _, cost in costs do
		total += cost[2]
		table.insert(rows, ui.row { ui.text { cost[1] }, ui.spacer(), ui.text { `${cost[2]}`, weight = "medium" } })
	end
	return ui.column { width = 250, scroll = true, style = { padding = 20, gap = 18, border = "left", border_color = "border" },
		ui.column { style = { gap = 2 },
			ui.text { `${total}`, size = "headline", weight = "semibold" },
			ui.text { `About ${math.floor(total / state.people + 0.5)} each`, tone = "muted" },
		},
		slider { label = "Nights", value = state.nights, min = 1, max = 5, width = 208, change = { set = "nights" } },
		slider { label = "People", value = state.people, min = 1, max = 6, width = 208, change = { set = "people" } },
		ui.divider {},
		ui.column { style = { gap = 10 }, table.unpack(rows) },
		ui.text { "Example prices. Tell me yours.", size = "small", tone = "muted" },
	}
end

return mod {
	tab = { title = "Big Sur", icon = "map", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		if state.asked ~= `{PEOPLE}-{NIGHTS}` then
			state.asked, state.people, state.nights = `{PEOPLE}-{NIGHTS}`, PEOPLE, NIGHTS
		end
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.set and tonumber(msg.value) then
			state[msg.set] = tonumber(msg.value)
		end
	end,
	view = function(state, app)
		local map = trip_map { id = "trip", title = TITLE, travel = "car", stops = STOPS }
		return if BUDGET then ui.row { grow = true, style = { gap = 0 }, map, budget(state) } else map
	end,
}
