local trip_map = use "trip-map"
local slider = use "slider"
local checkbox = use "checkbox"

local PACKING = { "Rain jacket", "Walking shoes", "Warm layer", "Binoculars", "Phone charger", "Water and snacks", "Offline map" }

local SUNDAY = {
	{ "9:00", "Breakfast", "In Big Sur, no rush" },
	{ "10:30", "Pfeiffer Beach", "Purple sand and the Keyhole Arch" },
	{ "12:30", "Lunch", "On a terrace over the ocean" },
	{ "2:00", "Drive back", "About three hours, up Highway 1" },
	{ "5:00", "San Francisco", "Home in time for dinner" },
}

local function line(label, amount, strong)
	return ui.row { align = "center",
		ui.text { label, weight = if strong then "semibold" else "normal" },
		ui.spacer(),
		ui.text { `${amount}`, weight = if strong then "semibold" else "normal" },
	}
end

return mod {
	tab = { title = "Big Sur", icon = "map", props = { chat = "right", width = 360, tabs = { { id = "budget", title = "Budget" }, { id = "packing", title = "Packing" }, { id = "sunday", title = "Sunday" } } } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.nights = state.nights or 1
		state.people = state.people or 2
		state.packed = state.packed or {}
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.set and tonumber(msg.value) then
			state[msg.set] = tonumber(msg.value)
		elseif type(msg) == "table" and msg.pack then
			state.packed[msg.pack] = not state.packed[msg.pack]
		end
	end,
	view = function(state, app, props)
		if props and props.tab == "budget" then
			local hotel, food = 220 * state.nights, 60 * state.people * (state.nights + 1)
			local total = hotel + food + 65 + 10
			return ui.column { grow = true, scroll = true, padding = "large", gap = "large",
				ui.column { gap = "none",
					ui.text { `${total}`, size = "headline", weight = "semibold" },
					ui.text { `About ${math.floor(total / state.people + 0.5)} each`, tone = "muted" },
				},
				slider { label = "Nights", value = state.nights, min = 1, max = 5, step = 1, width = 270, change = { set = "nights" } },
				slider { label = "People", value = state.people, min = 1, max = 6, step = 1, width = 270, change = { set = "people" } },
				ui.divider(),
				line("Hotel", hotel), line("Food", food), line("Gas", 65), line("Park fees", 10),
				ui.divider(),
				line("Total", total, true),
				ui.text { "Example prices. Tell me yours.", size = "small", tone = "muted" },
			}
		end
		if props and props.tab == "packing" then
			local list = { grow = true, scroll = true, padding = "large", gap = "normal",
				ui.text { "For two days on the coast", weight = "semibold" } }
			for _, item in PACKING do
				table.insert(list, checkbox { checked = state.packed[item] == true, label = item, msg = { pack = item } })
			end
			return ui.column(list)
		end
		if props and props.tab == "sunday" then
			local plan = { grow = true, scroll = true, padding = "large", gap = "large",
				ui.text { "Sunday, hour by hour", weight = "semibold" } }
			for _, step in SUNDAY do
				table.insert(plan, ui.row { gap = "normal",
					ui.row { width = 44, justify = "end", ui.text { step[1], tone = "muted" } },
					ui.column { gap = "none", grow = true,
						ui.text { step[2], weight = "semibold" },
						ui.text { step[3], size = "small", tone = "muted", wrap = true } },
				})
			end
			return ui.column(plan)
		end
		return trip_map { id = "trip", title = "Big Sur weekend", travel = "car", stops = {
			{ name = "San Francisco", lat = 37.7749, lon = -122.4194, note = "Start, Saturday morning" },
			{ name = "Monterey", lat = 36.6002, lon = -121.8947, place = "Monterey, California", note = "Lunch by the harbor" },
			{ name = "Point Lobos", lat = 36.5216, lon = -121.9528, place = "Point Lobos State Natural Reserve", note = "Saturday afternoon: a walk on the cliffs" },
			{ name = "Bixby Bridge", lat = 36.3714, lon = -121.9019, place = "Bixby Creek Bridge", note = "Stop for the view" },
			{ name = "Big Sur", lat = 36.2704, lon = -121.8081, place = "Big Sur", note = "The night, then a slow Sunday" },
		} }
	end,
}
