-- Index an immutable window snapshot once. Lists kept by the explorer only
-- contain stable IDs, so a reordered or temporarily incomplete snapshot is safe.
local function list(value: any): { any }
	return if type(value) == "table" then value else {}
end

local function text(value: any): string?
	return if type(value) == "string" and string.find(value, "%S") then value else nil
end

local function coordinate(lat: any, lon: any): boolean
	return type(lat) == "number" and math.abs(lat) <= 90 and type(lon) == "number" and math.abs(lon) <= 180
end

local function amount(value: any): number?
	return if type(value) == "number" and value >= 0 and value < math.huge then value else nil
end

-- Local images only. Leave the final folder and file access checks to ui.image.
local function panorama(value: any): any
	if type(value) ~= "table" then
		return nil
	end
	local src = text(value.src)
	if not src or string.find(src, "[:%c\\]") or string.find(src, "^//") or string.find(src, "..", 1, true) then
		return nil
	end
	return { src = src, credit = text(value.credit) }
end

local function placeOf(value: any): any
	if type(value) ~= "table" or not text(value.name) or not coordinate(value.lat, value.lon) then
		return nil
	end
	local id = if value.id == nil then value.name else text(value.id)
	if not id then
		return nil
	end
	local facts = {}
	for _, fact in list(value.facts) do
		if type(fact) == "table" and text(fact.label) and text(fact.value) then
			table.insert(facts, { label = fact.label, value = fact.value })
		end
	end
	local subtitle = table.concat({ text(value.category) or "", text(value.address) or "", text(value.note) or "" }, "\n")
	return {
		id = id, name = value.name, lat = value.lat, lon = value.lon,
		category = text(value.category), address = text(value.address), note = text(value.note),
		about = text(value.about), warning = text(value.warning), facts = facts, panorama = panorama(value.panorama),
		search = string.lower(`{value.name}\n{subtitle}\n{text(value.about) or ""}`),
	}
end

local MAX_STOPS = 25 -- ui.map's limit for a single routed journey.

local function ids(values: any): { string }
	local result: { string } = {}
	local seen = {}
	for _, id in ipairs(list(values)) do
		if text(id) and not seen[id] then
			table.insert(result, id)
			seen[id] = true
		end
	end
	return result
end

local function index(props: any): any
	local places: { string } = {}
	local byId: { [string]: any } = {}
	local skipped = 0
	for _, value in ipairs(list(props.places)) do
		local p = placeOf(value)
		if not p or byId[p.id] then
			skipped += 1
			continue
		end
		byId[p.id] = p
		table.insert(places, p.id)
	end
	local guides = {}
	for _, guide in ipairs(list(props.guides)) do
		if type(guide) == "table" and text(guide.name) then
			table.insert(guides, { name = guide.name, places = ids(guide.places) })
		end
	end
	local route = ids(props.route)
	if #route > MAX_STOPS then
		route = {}
	end
	return { places = places, byId = byId, skipped = skipped, guides = guides, route = route }
end

local function filter(book: any, places: { string }, query: string): { string }
	if query == "" then
		return places
	end
	local needle = string.lower(query)
	local matches = {}
	for _, id in places do
		local p = book.byId[id]
		if p and string.find(p.search, needle, 1, true) then
			table.insert(matches, id)
		end
	end
	return matches
end

local function coordinates(book: any, stops: { string }): { number }?
	if #stops < 2 or #stops > MAX_STOPS then
		return nil
	end
	local via = {}
	for _, id in stops do
		local p = book.byId[id]
		if not p then
			return nil
		end
		table.insert(via, p.lat)
		table.insert(via, p.lon)
	end
	return via
end

local function geometry(points: any): { number }?
	if type(points) ~= "table" or #points < 6 or #points > 10000 or #points % 2 ~= 0 then
		return nil
	end
	for i = 1, #points, 2 do
		if not coordinate(points[i], points[i + 1]) then
			return nil
		end
	end
	return points
end

local function matches<T>(values: any, stops: { T }): boolean
	if type(values) ~= "table" or #values ~= #stops then
		return false
	end
	for i, id in stops do
		if values[i] ~= id then
			return false
		end
	end
	return true
end

-- Never build a path from just the stops. A caller can supply instructions
-- without geometry, geometry without a time, or different trips per mode.
local function directions(options: any, stops: { string }, mode: string, via: { number }): any
	for _, d in ipairs(list(options)) do
		if type(d) ~= "table" or d.mode ~= mode or not matches(d.stops, stops) then
			continue
		end
		local steps = {}
		for _, step in ipairs(list(d.steps)) do
			if text(step) then
				table.insert(steps, step)
			end
		end
		local points = if matches(d.points, via) then nil else geometry(d.points)
		local seconds, meters = amount(d.seconds), amount(d.meters)
		if points or #steps > 0 or seconds or meters then
			return { steps = steps, points = points, seconds = seconds, meters = meters }
		end
	end
	return nil
end

local function summary(data: any): string
	local parts = {}
	if data.meters then
		table.insert(parts, if data.meters >= 1000 then string.format("%.1f km", data.meters / 1000) else `{math.round(data.meters)} m`)
	end
	if data.seconds then
		local minutes = math.round(data.seconds / 60)
		table.insert(parts, if minutes < 1 then "<1 min" elseif minutes < 60 then `{minutes} min` else `{minutes // 60} h {minutes % 60} min`)
	end
	return table.concat(parts, "  ·  ")
end

local api = {
	index = index, filter = filter, coordinates = coordinates, directions = directions,
	amount = amount, summary = summary, maxStops = MAX_STOPS,
}

return component {
	title = "Map Explorer Library",
	category = "Simple",
	icon = "map",
	description = "Local place index, search and exact itinerary matching for map-explorer.",
	when = "Used internally by map-explorer.",
	props = {},
	example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Place index and itineraries" else api
	end,
}
