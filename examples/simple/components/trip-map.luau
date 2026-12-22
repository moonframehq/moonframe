-- A trip over the whole space: the stops on a street map joined by road, and
-- a list of them with the real driving time of each leg, as the map finds it.

local route_map = use "route-map"

type Stop = { name: string, lat: number, lon: number, note: string? }
type Props = { id: string?, stops: { Stop }, travel: string?, title: string? }

-- Which leg a time is for: the places it joins and how, so a changed stop
-- does not keep the time of the one before.
local function leg_key(props: Props, index: number): string
	local from, to = props.stops[index], props.stops[index + 1]
	if from == nil or to == nil then
		return ""
	end
	return `{props.travel or "car"}:{from.lat},{from.lon}:{to.lat},{to.lon}`
end

-- A stop by what it is, not where it is in the list, which the agent changes.
local function stop_key(stop: Stop): string
	return `{stop.name}:{stop.lat},{stop.lon}`
end

local function spell(seconds: number): string
	local minutes = math.max(1, math.floor(seconds / 60 + 0.5))
	if minutes < 60 then
		return `{minutes} min`
	end
	return `{minutes // 60} h {string.format("%02d", minutes % 60)}`
end

return component {
	title = "Trip Map",
	category = "Simple",
	icon = "map",
	description = "A trip on a street map filling its space: numbered stops joined by road, and a card listing them with each leg's real travel time and the total.",
	when = "Planning a trip, a route, a day out, a set of places. One stop shows one place.",
	props = {
		["id"] = "an id of its own",
		["stops"] = "the places in order: { name, lat, lon, note? (\"2 nights\") }",
		["travel"] = "\"car\" (default), \"bike\" or \"walk\"",
		["title"] = "a heading over the list",
	},
	styles = {
		[".trip-card"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 8, shadow = "0 4px 16px #0000001f" },
		[".trip-stop"] = { padding = { 5, 8 }, radius = 7 },
		[".trip-stop:hover"] = { background = "list-hover" },
		[".trip-stop:selected"] = { background = "secondary" },
	},
	example = {
		id = "example",
		stops = {
			{ name = "San Francisco", lat = 37.7749, lon = -122.4194, note = "Start" },
			{ name = "Monterey", lat = 36.6002, lon = -121.8947 },
		},
	},

	init = function(previous: any)
		local state = previous or {}
		state.seconds = state.seconds or {}
		if type(state.stop) ~= "string" then
			state.stop = nil
		end
		return state
	end,

	update = function(state: any, msg: any, props: Props)
		if type(msg) ~= "table" then
			return
		end
		-- One that left the trip is not picked again if it comes back.
		local there = false
		for _, stop in props.stops do
			there = there or stop_key(stop) == state.stop
		end
		if not there then
			state.stop = nil
		end
		if msg.stop then
			-- A pin says which of the stops it is, a row its key.
			local pin = type(msg.stop) == "number" and props.stops[msg.stop]
			local stop = if pin then stop_key(pin) else msg.stop
			state.stop = if state.stop == stop then nil else stop
		elseif msg.leg and msg.route then
			state.seconds[leg_key(props, msg.route)] = msg.seconds
		end
		return state
	end,

	build = function(props: Props, state: any)
		local rows: { any } = {}
		local total: number, known = 0, true
		-- Where the picked stop is now; nowhere once it left the trip.
		local picked: number? = nil
		for index, stop in props.stops do
			local seconds: number? = if index > 1 then state.seconds[leg_key(props, index - 1)] else nil
			if index > 1 then
				total += seconds or 0
				known = known and seconds ~= nil
			end
			local key = stop_key(stop)
			if picked == nil and key == state.stop then
				picked = index
			end
			table.insert(rows, ui.row {
				class = "trip-stop",
				align = "center",
				selected = picked == index,
				msg = { stop = key },
				ui.row { width = 16, shrink = false, ui.text { tostring(index), size = "small", tone = "muted" } },
				ui.column {
					grow = true,
					gap = "none",
					ui.text { stop.name, truncate = true },
					stop.note and ui.text { stop.note, size = "small", tone = "muted", wrap = true },
				},
				seconds and ui.text { spell(seconds), size = "small", tone = "muted" },
			})
		end
		return ui.column {
			grow = true,
			gap = "none",
			route_map {
				stops = props.stops,
				travel = if #props.stops > 1 then props.travel or "car" else nil,
				selected = picked,
				routed = { leg = true },
				zoom = 11,
				grow = true,
			},
			#rows > 0 and ui.column {
				class = "trip-card",
				float = { at = "top-left", inset = 14 },
				width = 270,
				gap = "none",
				props.title and ui.text { props.title, weight = "semibold", style = { padding = { 4, 8 } } },
				ui.column { gap = "none", scroll = #rows > 9, height = if #rows > 9 then 380 else nil, table.unpack(rows) },
				known and #rows > 2 and ui.row { style = { padding = { 6, 8, 2, 8 } }, ui.text { "On the way", size = "small", tone = "muted" }, ui.spacer(), ui.text { spell(total), size = "small", weight = "medium" } },
			},
		}
	end,
}
