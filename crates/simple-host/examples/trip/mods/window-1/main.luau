-- A window as Simple's agent writes one: a map and what is left to book.
local checkbox = use "checkbox"
local trip_map = use "trip-map"

local STOPS = {
	{ id = "barcelona", name = "Barcelona", lat = 41.3874, lon = 2.1686, note = "3 nights" },
	{ id = "madrid", name = "Madrid", lat = 40.4168, lon = -3.7038, note = "2 nights" },
	{ id = "seville", name = "Seville", lat = 37.3891, lon = -5.9845, note = "3 nights" },
	{ id = "granada", name = "Granada", lat = 37.1773, lon = -3.5986, note = "2 nights" },
}

return mod {
	tab = { title = "Trip", icon = "map" },
	init = function(previous)
		local state = previous or {}
		state.booked = state.booked or {}
		state.note = state.note or ""
		return state
	end,
	update = function(state, msg)
		if msg.book then
			state.booked[msg.book] = not state.booked[msg.book] or nil
		elseif msg.field == "note" then
			state.note = msg.value
		end
	end,
	view = function(state)
		local rows = {}
		for _, stop in STOPS do
			table.insert(rows, checkbox { label = `{stop.name} booked`, checked = state.booked[stop.id] == true, msg = { book = stop.id } })
		end
		return ui.column {
			grow = true,
			gap = "none",
			trip_map { id = "trip", stops = STOPS },
			ui.column {
				padding = "large",
				gap = "normal",
				shrink = false,
				ui.text { "To book", weight = "semibold" },
				table.unpack(rows),
			},
			ui.row {
				padding = "large",
				ui.input { id = "note", value = state.note, placeholder = "A note for the trip", change = { field = "note" }, grow = true },
			},
		}
	end,
}
