-- How far along the window is: 1 the city, 2 the places, 3 the way, 4 all.
local STAGE = 4

local PINK = "#e8397f"
local PLACES = {
	{ name = "Ueno Park", note = "Lanterns under the trees", lat = 35.7141, lon = 139.7741 },
	{ name = "Chidorigafuchi", note = "Row a boat on the moat", lat = 35.6901, lon = 139.7462 },
	{ name = "Shinjuku Gyoen", note = "The latest trees to bloom", lat = 35.6852, lon = 139.7101 },
	{ name = "Yoyogi Park", note = "Bring a picnic", lat = 35.6717, lon = 139.6949 },
	{ name = "Meguro River", note = "At dusk, when it is lit", lat = 35.6413, lon = 139.6987 },
}

return mod {
	tab = { title = "Cherry blossoms", icon = "flower-2", props = { chat = "right", width = 320 } },
	agents = true,
	init = function(previous)
		return previous or { picked = 1 }
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.pin then
			state.picked = msg.pin
		end
	end,
	view = function(state)
		local pins, via, rows = {}, {}, { style = { gap = 0 } }
		for index, place in PLACES do
			table.insert(pins, { lat = place.lat, lon = place.lon, label = tostring(index), color = PINK, shape = "balloon", selected = index == state.picked })
			table.insert(via, place.lat)
			table.insert(via, place.lon)
			table.insert(rows, ui.row { align = "center", msg = { pin = index }, style = { gap = 14, padding = { 12, 20 }, background = if index == state.picked then "#fde3ed" else "#ffffff" },
				ui.row { width = 28, height = 28, align = "center", justify = "center", style = { radius = 14, background = PINK },
					ui.text { tostring(index), weight = "semibold", style = { color = "#ffffff" } } },
				ui.column { style = { gap = 1 }, ui.text { place.name, weight = "semibold", style = { color = "#2a1a21" } }, ui.text { place.note, size = "small", style = { color = "#8a6473" } } } })
		end
		return ui.row { grow = true, style = { gap = 0 },
			STAGE >= 4 and ui.column { width = 250, style = { background = "#ffffff", gap = 10 },
				ui.column { style = { padding = { 24, 20, 20, 20 }, gap = 4, background = PINK },
					ui.text { "Hanami", size = "headline", weight = "semibold", style = { color = "#ffffff" } },
					ui.text { "Five parks, one day", style = { color = "#ffffffd0" } } },
				ui.column(rows) },
			ui.map { grow = true, center = { 35.679, 139.732 }, zoom = if STAGE >= 2 then 12.3 else 10.5, glide = true, select = {},
				pins = if STAGE >= 2 then pins else nil,
				routes = if STAGE >= 3 then { { via = via, mode = "bike", color = PINK, stroke = 6 } } else nil },
		}
	end,
}
