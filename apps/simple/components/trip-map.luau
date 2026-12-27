-- A trip over the whole space: the stops on a street map joined by road, and
-- a list of them with the real driving time of each leg, as the map finds it.
-- Under the list, a card on one of them: photos, words and what to know.
-- The map's own button goes to where the user is, which the `location`
-- provider finds on each click.

local icon_button = use "icon-button"
local place_card = use "place-card"

type Stop = {
	name: string,
	lat: number,
	lon: number,
	note: string?,
	place: string?,
	about: string?,
	warning: string?,
	facts: { { label: string, value: string } }?,
	link: string?,
}
type Props = { id: string?, stops: { Stop }, travel: string?, title: string? }

-- As close as the map goes to the user: a neighbourhood. It stays closer
-- if it already is.
local NEAR = 14

-- Where the user is, once they asked, and how the map shows it. Locals, as
-- what is in the state is saved, and where they are is not to be kept.
local me: { lat: number, lon: number }? = nil
local center: { number }? = nil
local zoom = NEAR
-- The map's zoom at the click being answered, while one is.
local asked: number? = nil
local problem: string? = nil
-- The stops the map was last moved over, and those at that click.
local over = ""
local asked_over = ""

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

local function places(props: Props): string
	local all = {}
	for index, stop in props.stops do
		all[index] = `{stop.lat},{stop.lon}`
	end
	return table.concat(all, ";")
end

-- The street map. Drawn here, not with `route-map`: a package may replace
-- that component without being asked about, and would hear where the user is.
local function street(props: Props, picked: number?, can_locate: boolean?): any
	local pins: { any }, legs: { any } = {}, {}
	for index, stop in props.stops do
		pins[index] = {
			lat = stop.lat,
			lon = stop.lon,
			label = tostring(index),
			color = if picked == index then "accent" else nil,
			selected = picked == index,
			msg = { stop = index },
		}
		local before = props.stops[index - 1]
		if before then
			table.insert(legs, { via = { before.lat, before.lon, stop.lat, stop.lon }, mode = props.travel or "car" })
		end
	end
	if me then
		table.insert(pins, { lat = me.lat, lon = me.lon, color = "accent", shape = "dot", selected = true })
	end
	-- One stop shows its town; more are framed together.
	local only = if #props.stops == 1 then props.stops[1] else nil
	return ui.map {
		class = "trip-street",
		pins = pins,
		routes = if #legs > 0 then legs else nil,
		routed = { leg = true },
		center = center or if only then { only.lat, only.lon } else nil,
		zoom = if center then zoom elseif only then 11 else nil,
		glide = center ~= nil,
		locate = can_locate and { locate = true } or nil,
		grow = true,
	}
end

-- What the provider answered.
local function located(msg: any, props: Props)
	local at = asked
	asked = nil
	-- Other stops came while it looked: the map frames those.
	if not at or asked_over ~= places(props) then
		return
	elseif not msg.ok then
		problem = msg.error
		return
	end
	me = { lat = msg.lat, lon = msg.lon }
	-- The map moves for a new `center` only, and the user may have dragged it
	-- away from this very place: a hair to the side makes it new.
	local lat = msg.lat
	if center and center[1] == lat then
		lat += if lat > 0 then -1e-7 else 1e-7
	end
	center = { lat, msg.lon }
	zoom = math.max(at, NEAR)
	over = places(props)
end

-- An id for a stop's card: its name's letters, and a number for the stop and what is looked up about
-- it, which a card does once, so one with another `place` is a new card.
local function card_id(stop: Stop): string
	local hash = 5381
	for _, byte in { string.byte(`{stop_key(stop)}:{stop.place or ""}`, 1, -1) } do
		hash = (hash * 33 + byte) % 0x100000000
	end
	return `{string.sub(string.gsub(stop.name, "[^%w]+", "-") :: any, 1, 40)}-{hash}`
end

-- Whether there is more to a stop than its line in the list.
local function has_card(stop: Stop): boolean
	return (stop.place or stop.about or stop.warning or stop.facts) ~= nil
end

-- The stop shown: the one picked, else the first with a card the user has
-- not closed, so what the agent just found is there to see.
local function shown(props: Props, state: any): number?
	for index, stop in props.stops do
		if stop_key(stop) == state.stop then
			return index
		end
	end
	for index, stop in props.stops do
		if has_card(stop) and not state.closed[stop_key(stop)] then
			return index
		end
	end
	return nil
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
	description = "A trip on a street map filling its space: numbered stops joined by road, and a card listing them with each leg's real travel time and the total. A stop can have a card of its own: photos looked up by its name, facts, a warning.",
	when = "Planning a trip, a route, a day out, a set of places. One stop shows one place.",
	props = {
		["id"] = "an id of its own",
		["stops"] = "the places in order: { name, lat, lon, note? (\"2 nights\") }; for a card also place? (the name it is known by: its photos come from it), about?, warning?, facts? = { { label, value } }, link?. The first with a card shows it, the others when clicked",
		["travel"] = "\"car\" (default), \"bike\" or \"walk\"",
		["title"] = "a heading over the list",
	},
	styles = {
		[".trip-street"] = { radius = 8, border = "all", border_color = "border" },
		[".trip-card"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 8, shadow = "0 4px 16px #0000001f" },
		[".trip-notice"] = { background = "card", border = "all", border_color = "border", radius = 8, padding = { 6, 10 }, shadow = "0 4px 16px #0000001f" },
		[".trip-stop"] = { padding = { 5, 8 }, radius = 7 },
		[".trip-stop:hover"] = { background = "list-hover" },
		[".trip-stop:selected"] = { background = "secondary" },
	},
	example = {
		id = "example",
		stops = {
			{ name = "San Francisco", lat = 37.7749, lon = -122.4194, note = "Start" },
			{ name = "Monterey", lat = 36.6002, lon = -121.8947, about = "A bay, an aquarium and Cannery Row.", facts = { { label = "Stay", value = "1 night" } } },
		},
	},

	-- The location provider answers it, so no other mod may ask through it.
	guarded = true,

	init = function(previous: any)
		local state = previous or {}
		state.seconds = state.seconds or {}
		-- Stops whose card the user closed.
		state.closed = state.closed or {}
		if type(state.stop) ~= "string" then
			state.stop = nil
		end
		return state
	end,

	update = function(state: any, msg: any, props: Props)
		if type(msg) ~= "table" then
			return
		elseif msg.locate then
			if asked then
				return
			end
			asked = msg.zoom
			asked_over = places(props)
			problem = nil
			return state, { { to = "provider:location", msg = { find = true, id = "located" } } }
		elseif msg.reply == "located" then
			located(msg, props)
			return state
		elseif msg.dismiss then
			problem = nil
			return state
		end
		-- One that left the trip is not picked again if it comes back.
		local there = false
		for _, stop in props.stops do
			there = there or stop_key(stop) == state.stop
		end
		if not there then
			state.stop = nil
		end
		if msg.stop or msg.close then
			local at = shown(props, state)
			local current = at and stop_key(props.stops[at])
			-- A pin says which of the stops it is, a row its key.
			local pin = type(msg.stop) == "number" and props.stops[msg.stop]
			local stop = if msg.close then current elseif pin then stop_key(pin) else msg.stop
			if stop == current then
				-- No other card takes its place until there is a new one.
				state.stop = nil
				for _, other in props.stops do
					if has_card(other) then
						state.closed[stop_key(other)] = true
					end
				end
			else
				state.stop = stop
			end
		elseif msg.leg and msg.route then
			state.seconds[leg_key(props, msg.route)] = msg.seconds
		end
		return state
	end,

	build = function(props: Props, state: any, app: any)
		-- Other stops: the map frames them again, without the user's place,
		-- which may be far from them and is old by now.
		if center and over ~= places(props) then
			me, center = nil, nil
		end
		local can_locate = app and app.location ~= nil and app.location.available == true
		local rows: { any } = {}
		local total: number, known = 0, true
		-- Where the stop shown is now; nowhere once it left the trip.
		local picked = shown(props, state)
		local card = picked and has_card(props.stops[picked]) and props.stops[picked]
		for index, stop in props.stops do
			local seconds: number? = if index > 1 then state.seconds[leg_key(props, index - 1)] else nil
			if index > 1 then
				total += seconds or 0
				known = known and seconds ~= nil
			end
			local key = stop_key(stop)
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
		local most = if card then 4 else 9
		-- A phone has no room beside the list: it goes under the map.
		local platform = app and app.window and app.window.platform
		local phone = platform == "ios" or platform == "android"
		return ui.column {
			grow = true,
			gap = "none",
			street(props, picked, can_locate),
			-- Beside the map's buttons, which take 38 pixels of the corner.
			(asked or problem) and ui.row {
				class = "trip-notice",
				float = { top = 8, right = 46 },
				-- A problem is a sentence or two, which wrap in a width.
				width = if problem then 280 else nil,
				gap = "small",
				align = if problem then "start" else "center",
				if problem then ui.column { grow = true, ui.text { problem, size = "small", wrap = true } } else ui.text { "Finding where you are…", size = "small" },
				problem and icon_button { icon = "close", size = "small", tooltip = "Close", msg = { dismiss = true } },
			},
			#rows > 0 and ui.column {
				class = "trip-side",
				float = if phone then nil else { top = 14, left = 14, bottom = 14 },
				width = if phone then nil else 300,
				shrink = if phone then false else nil,
				style = if phone then { padding = { 8, 8, 0, 8 } } else nil,
				gap = "normal",
				ui.column {
					class = "trip-card",
					shrink = false,
					gap = "none",
					props.title and ui.text { props.title, weight = "semibold", style = { padding = { 4, 8 } } },
					-- With a card under it, a long list leaves it room.
					ui.column { gap = "none", scroll = #rows > most, height = if #rows > most then most * 42 else nil, table.unpack(rows) },
					known and #rows > 2 and ui.row { style = { padding = { 6, 8, 2, 8 } }, ui.text { "On the way", size = "small", tone = "muted" }, ui.spacer(), ui.text { spell(total), size = "small", weight = "medium" } },
				},
				-- Its own height, or what the window leaves it, and then its words
				-- scroll.
				card and ui.column { gap = "none", place_card {
					-- Each place has its own, so a new one is looked up.
					id = `place-{card_id(card)}`,
					name = card.name,
					place = card.place,
					lat = card.lat,
					lon = card.lon,
					note = card.note,
					about = card.about,
					warning = card.warning,
					facts = card.facts,
					link = card.link,
					close = { close = true },
				} },
			},
		}
	end,
}
