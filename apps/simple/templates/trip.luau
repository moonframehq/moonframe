-- Fixed walking legs and weather observations keep the itinerary usable offline.
local metric = use "metric"
local segmented = use "segmented"
local stops = {
	{ name = "Wharf", walk = 0, temp = 15, rain = 30, sky = "Morning mist", note = "Coffee by the fish market" },
	{ name = "Dunes", walk = 25, temp = 17, rain = 10, sky = "Clearing", note = "Follow the raised path" },
	{ name = "Light", walk = 40, temp = 14, rain = 45, sky = "Windy", note = "Pack a windbreaker" },
}

return mod<<any>> {
	tab = { title = "Weather", icon = "map-pin", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { selected = 1, unit = "C", notes = {}, visited = {} } end,
	update = function(state, msg)
		if msg.city then state.city = msg.value
		elseif msg.add then
			local city = string.match(state.city or "", "^%s*(.-)%s*$") or ""
			state.favorites = state.favorites or {}
			if city ~= "" and not table.find(state.favorites, city) and #state.favorites < 12 then
				table.insert(state.favorites, city)
				state.city = ""
			end
		elseif msg.remove then table.remove(state.favorites, msg.remove)
		elseif msg.select then state.unit = msg.select
		elseif msg.stop then state.selected = msg.stop
		elseif msg.note then state.notes[msg.note] = msg.value
		elseif msg.visit then state.visited[msg.visit] = not state.visited[msg.visit] end
	end,
	view = function(state, app)
		local weather = (app :: any).weather
		local places = if weather then weather.places or {} else {}
		local favorites: { string } = state.favorites or {}
		local forecasts: { any } = {}
		local function degrees(value: number): number
			return if state.unit == "C" then math.round(value) else math.round(value * 1.8 + 32)
		end
		for _, place in places do
			if #favorites > 0 and not table.find(favorites, place.name) then continue end
			local week: { any } = {}
			for i, day in place.days or {} do
				if i > 7 then break end
				local rain = if day.rain then `{day.rain}%` else "—"
				table.insert(week, ui.row { ui.text(day.date), ui.spacer(),
					ui.text { `{degrees(day.high)}° / {degrees(day.low)}° · Rain {rain}` } })
			end
			table.insert(forecasts, ui.column {
				ui.text { place.name, weight = "semibold" },
				place.error and ui.text { place.error, tone = "warning", wrap = true },
				#week == 0 and ui.text { "Forecast pending", tone = "muted" },
				table.unpack(week),
			})
		end
		local pins: { any } = {}
		for i, name in favorites do
			table.insert(pins, ui.row { align = "center", ui.text(name), ui.spacer(),
				ui.button { "Remove", small = true, msg = { remove = i } } })
		end
		local route: { any } = {}
		local time = 0
		for i, stop in stops do
			if i <= state.selected then time += stop.walk end
			if i > 1 then table.insert(route, ui.text { `— {stop.walk}m —`, tone = "muted", size = "small" }) end
			table.insert(route, ui.button { stop.name, small = true, variant = if state.selected == i then "outline" else "ghost",
				icon = if state.visited[stop.name] then "circle-check" else "map-pin", msg = { stop = i } })
		end
		local stop = stops[state.selected]

		return ui.column { padding = "large", scroll = true, grow = true, gap = "large",
			ui.text { "Seven-day forecast", size = "title", weight = "semibold" },
			ui.row { ui.input { id = "city", placeholder = "Favorite city", value = state.city or "", grow = true, change = { city = true }, submit = { add = true } },
				ui.button { "Save city", disabled = #favorites >= 12, msg = { add = true } },
				segmented { selected = state.unit, options = { { label = "C" }, { label = "F" } } },
			},
			ui.text { "Saved names filter the places you add in the Weather plugin. No location is inferred.", tone = "muted", wrap = true },
			ui.column { table.unpack(pins) },
			if #forecasts == 0 then ui.text { "No matching forecast. Enable Weather and add the city there.", wrap = true } else ui.column { table.unpack(forecasts) },
			ui.divider(),
			ui.text { "Coast walk · Demo route and weather", size = "title", weight = "semibold" },
			ui.row { align = "center", gap = "small", table.unpack(route) },
			ui.text { `{stop.name} · {time} min from start`, weight = "semibold" },
			ui.row { align = "center", gap = "large",
				metric { label = stop.sky, value = `{degrees(stop.temp)}°{state.unit}` },
				metric { label = "Rain chance", value = `{stop.rain}%` },

			},
			ui.input { id = `note-{state.selected}`, value = state.notes[stop.name] or stop.note, change = { note = stop.name } },
			ui.button { if state.visited[stop.name] then "Mark unvisited" else "Mark visited", msg = { visit = stop.name } },
		}
	end,
}
