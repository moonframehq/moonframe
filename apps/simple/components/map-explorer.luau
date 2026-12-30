-- A local library first. Only the two labelled online actions can produce
-- tile requests and street routes, and neither choice survives a new snapshot.
local library: any = use "map-explorer-library" {}
local overview = use "map-explorer-surface"
local lightbox = use "lightbox"
local segmented = use "segmented"
local searchField = use "search-field"
local iconButton = use "icon-button"

type Place = {
	id: string?, name: string, lat: number, lon: number,
	category: string?, address: string?, note: string?, about: string?, warning: string?,
	facts: { { label: string, value: string } }?, panorama: { src: string, credit: string? }?,
}
type Guide = { name: string, places: { string } }
type Directions = {
	stops: { string }, mode: string, steps: { string }?, points: { number }?, meters: number?, seconds: number?,
}
type Props = {
	id: string, title: string?, places: { Place }, guides: { Guide }?, route: { string }?,
	travel: string?, directions: { Directions }?, style: string?,
}
type State = { saved: { string }, guides: { Guide }, route: { string }?, travel: string?, style: string? }
local PAGE = 12
local TABS = { { label = "Places" }, { label = "Saved" }, { label = "Guides" }, { label = "Route" } }
local MODES = { { id = "walk", label = "Walk" }, { id = "bike", label = "Bike" }, { id = "car", label = "Drive" } }
local STYLES = {
	{ id = "carto-voyager", label = "Streets" },
	{ id = "carto-light", label = "Light" },
	{ id = "carto-dark", label = "Dark" },
}

-- The module is per instance. Search text, selection, camera, draft name,
-- network permission and routing receipts stay out of saved state.
local tab, query, page = "Places", "", 1
local selected: string? = nil
local guide: Guide? = nil
local editing, draft, removing = false, "", false
local undo: { string }? = nil
local narrow = false
local panelHeight: number? = nil
local scroll = 0
local width, height = nil :: number?, nil :: number?
local photo: any = nil
local online: Props? = nil
local request, live = 0, false
local receipt: any = nil
local snapshot: Props? = nil

local function bookOf(props: Props): any
	return ui.memo("book", { props }, function() return library.index(props) end)
end

local function option(options: { any }, id: string?): any
	for _, item in options do
		if item.id == id then
			return id
		end
	end
	return options[1].id
end

local function stopRouting()
	live, receipt = false, nil
end

local function closeDetails()
	scroll += 1
	selected, editing, draft, photo = nil, false, "", nil
end

local function switch(name: string)
	tab, page, query, guide, removing = name, 1, "", nil, false
	closeDetails()
	if name ~= "Route" then
		stopRouting()
	end
end

local function editRoute(state: State, route: { string }, nextRoute: { string })
	stopRouting()
	undo, state.route = route, nextRoute
end

local function toggle(items: { string }, id: string)
	local at = table.find(items, id)
	if at then
		table.remove(items, at)
	else
		table.insert(items, id)
	end
end

local function createGuide(state: State, route: { string })
	local name = string.match(draft, "^%s*(.-)%s*$")
	if not editing or not name or name == "" then
		return
	end
	local places: { string } = if selected then { selected } elseif tab == "Route" then table.clone(route) else {}
	table.insert(state.guides, { name = name, places = places })
	editing, draft = false, ""
	if not selected then
		switch("Guides")
		guide = state.guides[#state.guides]
	end
end

local function change(state: State, msg: any, props: Props)
	local book = bookOf(props)
	local route: { string } = state.route or book.route
	if msg == "close" then
		closeDetails()
	elseif msg == "reset" then
		page, query = 1, ""
		closeDetails()
	elseif msg == "online" then
		online = props
	elseif msg == "offline" then
		online = nil
		stopRouting()
	elseif msg == "route-online" and tab == "Route" and online == props and library.coordinates(book, route) then
		request += 1
		live, receipt = true, nil
	elseif msg == "stop-routing" then
		stopRouting()
	elseif msg == "photo" and selected and book.byId[selected] and book.byId[selected].panorama then
		photo = {}
	elseif msg == "dismiss" then
		photo = nil
	elseif msg == "guides" then
		editing, draft = not editing, ""
	elseif msg == "create" then
		createGuide(state, route)
	elseif msg == "delete" and guide then
		local index = table.find(state.guides, guide)
		if index and removing then
			table.remove(state.guides, index)
			switch("Guides")
		else
			removing = true
		end
	elseif msg == "use-guide" and guide and #guide.places > 0 and #guide.places <= library.maxStops then
		editRoute(state, route, table.clone(guide.places))
		switch("Route")
	elseif msg == "undo" and undo then
		stopRouting()
		state.route, undo = undo, nil
		closeDetails()
	elseif msg == "clear" then
		editRoute(state, route, {})
		closeDetails()
	elseif type(msg) ~= "table" then
		return
	elseif msg.plot then
		width, height = msg.width, msg.height
	elseif msg.measure then
		narrow = msg.width < 680
		panelHeight = if narrow then math.floor(msg.height * 0.52) else nil
	elseif msg.tab then
		switch(msg.tab)
	elseif msg.msg == "search" then
		page, query = 1, msg.value
		closeDetails()
	elseif msg.page then
		page = msg.page
		closeDetails()
	elseif msg.pick and book.byId[msg.pick] then
		closeDetails()
		selected = msg.pick
	elseif msg.msg == "viewed" and photo then
		photo = { zoom = msg.zoom, center = msg.center }
	elseif msg.save and (book.byId[msg.save] or table.find(state.saved, msg.save)) then
		toggle(state.saved, msg.save)
		if tab == "Saved" then
			closeDetails()
		end
	elseif msg.guide then
		switch("Guides")
		guide = if msg.mine then state.guides[msg.guide] else book.guides[msg.guide]
	elseif msg.member and selected and state.guides[msg.member] then
		toggle(state.guides[msg.member].places, selected)
		if guide and guide == state.guides[msg.member] and not table.find(guide.places, selected) then
			closeDetails()
		end
	elseif msg.msg == "draft" then
		draft = msg.value
	elseif msg.msg == "create" then
		createGuide(state, route)
	elseif msg.add and book.byId[msg.add] and #route < library.maxStops and not table.find(route, msg.add) then
		local nextRoute = table.clone(route)
		table.insert(nextRoute, msg.add)
		editRoute(state, route, nextRoute)
	elseif msg.stop and route[msg.stop] then
		local nextRoute = table.clone(route)
		local id = table.remove(nextRoute, msg.stop)
		if msg.move and id then
			table.insert(nextRoute, math.clamp(msg.stop + msg.move, 1, #route), id)
		elseif selected == id then
			closeDetails()
		end
		editRoute(state, route, nextRoute)
	elseif msg.mode then
		state.travel = option(MODES, msg.mode)
		stopRouting()
	elseif msg.style then
		state.style = option(STYLES, msg.style)
	elseif live and online == props and msg.journey == request and msg.route == 1 then
		local seconds, meters = library.amount(msg.seconds), library.amount(msg.meters)
		if seconds and meters then
			receipt = { seconds = seconds, meters = meters }
		end
	end
end

local function hint(label: string): Element
	return ui.text { label, size = "small", wrap = true, tone = "muted" }
end

local function guideEditor(state: State): Element
	local choices: { Element } = {}
	if selected then
		for i, group in state.guides do
			local member = table.find(group.places, selected) ~= nil
			table.insert(choices, ui.row {
				class = "explorer-row", selected = member, align = "center",
				msg = { member = i }, accessibility_label = `{if member then "Remove from" else "Add to"} {group.name}`,
				ui.icon { name = if member then "check" else "plus", size = "small", tone = "accent" },
				ui.text { group.name, truncate = true },
			})
		end
	end
	return ui.column {
		gap = "small",
		ui.row {
			align = "center", gap = "small",
			ui.input { id = "new-guide", value = draft, placeholder = "Guide name", grow = true, change = "draft", submit = "create" },
			ui.button { "Create", variant = "primary", small = true, msg = "create", disabled = not string.find(draft, "%S") },
		},
		table.unpack(choices),
	}
end

-- This view works offline, including when the Trip Map plugin is disabled.
local function placeDetails(place: any): Element
	local facts: { Element } = {}
	for _, fact in place.facts or {} do
		table.insert(facts, ui.text { `{fact.label}: {fact.value}`, wrap = true, size = "small" })
	end
	local subtitle = place.address or place.category
	return ui.column {
		gap = "small",
		ui.row {
			align = "center",
			ui.column { grow = true, ui.text { place.name, weight = "semibold", wrap = true } },
			iconButton { icon = "x", tooltip = "Close", msg = "close" },
		},
		subtitle and hint(subtitle),
		place.about and ui.text { place.about, wrap = true },
		place.warning and ui.text { place.warning, tone = "danger", wrap = true },
		table.unpack(facts),
	}
end

local function details(state: State, place: any, route: { string }): Element
	local saved = table.find(state.saved, place.id) ~= nil
	local at = table.find(route, place.id)
	local picture = place.panorama
	local coords = string.format("%.5f, %.5f", place.lat, place.lon)
	return ui.column {
		gap = "small", shrink = false,
		placeDetails(place),
		place.note and hint(place.note),
		ui.row { align = "center", gap = "small", copy = coords, tooltip = "Copy coordinates",
			ui.icon { name = "map-pin", size = "small", tone = "muted" }, hint(coords),
		},
		ui.row {
			gap = "small", align = "center", wrap = true,
			ui.button { if saved then "Unsave" else "Save", icon = if saved then "bookmark-check" else "bookmark", variant = "outline", small = true, msg = { save = place.id } },
			ui.button { if at then `Stop {at}` else "Add stop", icon = "route", variant = "primary", small = true,
				disabled = at ~= nil or #route >= library.maxStops, msg = { add = place.id } },
			ui.button { "Organize", small = true, variant = "ghost", msg = "guides" },
		},
		editing and guideEditor(state),
		if picture then ui.button { "View panorama", icon = "image", variant = "outline", small = true, msg = "photo" }
			else hint("Panorama unavailable"),
		picture and photo and lightbox {
			open = true, dismiss = "dismiss", change = "viewed", zoom = photo.zoom, center = photo.center,
			pictures = { { src = picture.src, title = if picture.credit then `{place.name} · {picture.credit}` else place.name } },
		},
	}
end

local function guideList(state: State, book: any): Element
	local rows: { Element } = {}
	local function section(label: string, groups: { Guide }, mine: boolean)
		if #groups == 0 then
			return
		end
		table.insert(rows, hint(label))
		for i, item in groups do
			table.insert(rows, ui.row {
				class = "explorer-row", align = "center", msg = { guide = i, mine = mine }, accessibility_label = `Open {item.name}`,
				ui.icon { name = "book-open", tone = "accent" },
				ui.column { grow = true, ui.text { item.name, weight = "medium", truncate = true } },
				hint(tostring(#item.places)), ui.icon { name = "chevron-right", size = "small", tone = "muted" },
			})
		end
	end
	section("My guides", state.guides, true)
	section("From this window", book.guides, false)
	return ui.column {
		shrink = false, gap = "small",
		ui.button { if editing then "Cancel" else "New guide", small = true, variant = "outline", msg = "guides" },
		editing and guideEditor(state),
		#rows == 0 and hint("Select a place and choose Organize to collect it in a guide."),
		table.unpack(rows),
	}
end

local function guideHeader(state: State, current: Guide): Element
	local count = #current.places
	return ui.column {
		shrink = false, gap = "small",
		ui.row { align = "center", gap = "small",
			iconButton { icon = "chevron-left", size = "small", tooltip = "All guides", msg = { tab = "Guides" } },
			ui.text { current.name, weight = "semibold", truncate = true },
		},
		ui.row { gap = "small", wrap = true,
			ui.button { "Use as route", small = true, variant = "outline", msg = "use-guide", disabled = count == 0 or count > library.maxStops },
			table.find(state.guides, current) and ui.button { if removing then "Confirm delete" else "Delete guide", small = true, variant = "ghost", msg = "delete" },
		},
		count > library.maxStops and hint("A route holds up to 25 places."),
		count == 0 and hint("Choose Organize on a place to add it here."),
	}
end

local function journey(state: State, route: { string }, mode: string, via: any, supplied: any): Element
	local steps: { Element } = {}
	local status: string
	if #route < 2 then
		status = "Add at least two stops from Places, Saved or a guide."
	elseif not via then
		status = "Directions unavailable. Remove missing stops or restore them in the window."
	elseif live then
		status = if receipt then `Street route · {library.summary(receipt)}`
			else "No street route confirmed. Faint straight lines only connect stops. Routing may be unavailable."
	elseif supplied then
		local summary = library.summary(supplied)
		status = if summary == "" then "Supplied directions" else `Supplied directions · {summary}`
		for i, step in supplied.steps do
			table.insert(steps, hint(`{i}. {step}`))
		end
	elseif online then
		status = "Get directions sends the ordered stop coordinates and travel mode to routing.openstreetmap.de."
	else
		status = "No directions supplied for this trip. Load streets to request a route."
	end
	return ui.column {
		shrink = false, gap = "small",
		ui.row { align = "center", gap = "small",
			ui.text { `{#route} / 25 stops`, weight = "semibold" }, ui.spacer(),
			undo and ui.button { "Undo", small = true, variant = "ghost", msg = "undo" },
			#route > 0 and ui.button { "Clear", small = true, variant = "ghost", msg = "clear" },
		},
		segmented { options = MODES, selected = mode, event = "mode", small = true },
		ui.text { status, wrap = true, size = "small", weight = if supplied or receipt then "medium" else "normal" },
		online and via and not supplied and ui.button {
			if live then "End directions" else "Get directions", small = true, variant = "outline",
			msg = if live then "stop-routing" else "route-online",
			asks = if live then nil else "Send these stops and travel mode to routing.openstreetmap.de for directions?",
		},
		#route > 0 and not selected and ui.button {
			if editing then "Cancel" else "Save as guide", small = true, variant = "ghost", msg = "guides",
		},
		editing and not selected and guideEditor(state),
		table.unpack(steps),
	}
end

local function row(p: any, id: string, index: number, count: number, saved: boolean): Element
	local name = if p then p.name else `Unavailable · {id}`
	local detail = p and (p.category or p.note or p.address)
	local route = tab == "Route"
	return ui.row {
		gap = "none", align = "center", shrink = false,
		ui.row {
			class = "explorer-row", grow = true, align = "center", gap = "small",
			msg = p and { pick = id }, selected = id == selected, accessibility_label = name,
			ui.row { class = "explorer-number", align = "center", justify = "center", width = 24, height = 24,
				ui.text { tostring(index), size = "small", weight = "medium" },
			},
			ui.column { grow = true, gap = "none",
				ui.text { name, truncate = true, weight = "medium" },
				detail and ui.text { detail, tone = "muted", size = "small", truncate = true },
			},
			saved and not route and ui.icon { name = "bookmark", size = "small", tone = "accent" },
		},
		route and iconButton { icon = "arrow-up", size = "small", tooltip = `Move {name} up`, disabled = index == 1, msg = { stop = index, move = -1 } },
		route and iconButton { icon = "arrow-down", size = "small", tooltip = `Move {name} down`, disabled = index == count, msg = { stop = index, move = 1 } },
		route and iconButton { icon = "close", size = "small", tooltip = `Remove {name}`, msg = { stop = index } },
		not p and tab == "Saved" and iconButton { icon = "close", size = "small", tooltip = "Forget place", msg = { save = id } },
	}
end

local function surface(props: Props, state: State, pins: { any }, via: any, mode: string, supplied: any): Element
	local style = option(STYLES, state.style or props.style)
	local points = supplied and supplied.points
	local body: Element
	if online == props and #pins > 0 then
		local markers: { any } = {}
		local focus = nil
		for i, pin in pins do
			markers[i] = { lat = pin.lat, lon = pin.lon, selected = pin.selected, msg = pin.msg, label = pin.label }
			if pin.selected or #pins == 1 then
				focus = { pin.lat, pin.lon }
			end
		end
		local routes: { MapRoute } = {}
		if live and via then
			table.insert(routes, { via = via, mode = mode :: any })
		elseif points then
			table.insert(routes, { points = points })
		end
		body = ui.map {
			grow = true, pins = markers, provider = style, routes = routes,
			routed = if live and via then { journey = request } else nil,
			center = focus, zoom = if focus then 14 else nil, glide = focus ~= nil,
			style = { radius = 12, color = "accent" },
		}
	else
		body = overview { pins = pins, width = width, height = height, points = points }
	end
	return ui.column {
		grow = true, gap = "small",
		ui.row {
			shrink = false, align = "center", gap = "small", wrap = true,
			if online then segmented { options = STYLES, selected = style, small = true, event = "style" }
				else ui.text { "Offline overview", weight = "semibold" },
			ui.spacer(),
			if online then ui.button { "Go offline", variant = "outline", small = true, msg = "offline" }
				else ui.button { "Load streets", variant = "outline", icon = "map", small = true, disabled = #pins == 0,
					asks = "Allow CARTO to receive visible map areas for this set of places?", msg = "online" },
		},
		body,
		ui.row {
			shrink = false, gap = "small", align = "center",
			ui.column { grow = true, hint(if online then "CARTO tiles · Go offline for the local overview."
				else "Load streets shares visible map areas with CARTO for this session.") },
			online and selected and ui.button { "Fit pins", variant = "ghost", small = true, msg = "close" },
		},
	}
end

local function build(props: Props, state: State): Element
	local book = bookOf(props)
	if props ~= snapshot then
		if guide and not table.find(state.guides, guide) then
			guide = nil
		end
		snapshot, online, undo, page = props, nil, nil, 1
		stopRouting()
		closeDetails()
	end
	local route: { string } = state.route or book.route
	local mode = option(MODES, state.travel or props.travel)
	local routing = tab == "Route"
	local via = if routing then library.coordinates(book, route) else nil
	local supplied = if via then ui.memo("directions", { props, route, mode }, function()
		return library.directions(props.directions, route, mode, via)
	end) else nil
	local searching = tab == "Places" or tab == "Saved"
	local ids: { string } = if routing then route elseif guide then guide.places
		elseif tab == "Saved" then state.saved else book.places
	if searching and query ~= "" then
		ids = if tab == "Saved" then library.filter(book, ids, query)
			else ui.memo("search", { book, query }, function() return library.filter(book, ids, query) end)
	end
	local browsingGuides = tab == "Guides" and not guide
	local count = #ids
	local size = if routing then library.maxStops else PAGE
	local start = (math.clamp(page, 1, math.max(1, math.ceil(count / size))) - 1) * size + 1
	local last = math.min(start + size - 1, count)
	local rows: { Element } = {}
	local pins: { any } = {}
	for i = start, last do
		local id = ids[i]
		local p = book.byId[id]
		local index = i - start + 1
		if p then
			table.insert(pins, { name = p.name, lat = p.lat, lon = p.lon, selected = selected == id,
				label = tostring(index), msg = { pick = id } })
		end
		if not browsingGuides then
			table.insert(rows, row(p, id, index, count, table.find(state.saved, id) ~= nil))
		end
	end
	local place = selected and book.byId[selected]
	local side = ui.column {
		height = panelHeight, width = if narrow then nil else 318, shrink = false, gap = "normal",
		ui.row { align = "center", gap = "small",
			ui.icon { name = "map", tone = "accent" },
			ui.column { grow = true, ui.text { props.title or "Explore", size = "title", weight = "semibold", truncate = true } },
			ui.button { `{#route} stops`, small = true, variant = "ghost", icon = "route", msg = { tab = "Route" } },
		},
		ui.row { segmented { options = TABS, selected = tab, event = "tab", grow = true, small = true } },
		searching and ui.row {
			searchField { id = "places", grow = true, icon = true, placeholder = "Search places", value = query, change = "search", cancel = "reset" },
			query ~= "" and iconButton { icon = "close", tooltip = "Clear search", size = "small", msg = "reset" },
		},
		ui.column {
			grow = true, scroll = "y", gap = "small", scroll_to = { y = 0, seq = scroll },
			place and details(state, place, route),
			browsingGuides and not place and guideList(state, book),
			guide and guideHeader(state, guide),
			routing and journey(state, route, mode, via, supplied),
			tab == "Places" and book.skipped > 0 and hint(`Skipped {book.skipped} invalid or duplicate places.`),
			searching and count == 0 and hint(if query ~= "" then "No matching places" elseif tab == "Saved" then "Save a place to find it here." else "No places supplied"),
			not routing and not browsingGuides and count > 0 and ui.row {
				align = "center", gap = "small", hint(`{start}–{last} of {count}`), ui.spacer(),
				count > size and iconButton { icon = "chevron-left", tooltip = "Previous places", disabled = start == 1, msg = { page = (start - 1) / size } },
				count > size and iconButton { icon = "chevron-right", tooltip = "Next places", disabled = last == count, msg = { page = (start - 1) / size + 2 } },
			},
			table.unpack(rows),
		},
	}
	local layout: StackProps = {
		grow = true, style = { padding = 12, gap = 14 },
		-- A long result list must scroll within its half on narrow screens.
		ui.row { float = "fill", scroll = "both", scrollbar = false, measure = { measure = true } },
		side, surface(props, state, pins, via, mode, supplied),
	}
	return if narrow then ui.column(layout) else ui.row(layout)
end

return component {
	title = "Map Explorer",
	category = "Simple",
	icon = "map",
	description = "Search a local collection, save places and guides, and arrange an itinerary with optional street maps and directions.",
	when = "A growing Simple window for exploring supplied places. Starts offline. The user enables tiles and routing separately.",
	guarded = "alone",
	props = {
		["id"] = "stable instance name for saved places, guides, route and style",
		["title"] = "window heading",
		["places"] = "list of { id (unique, defaults to name), name, lat, lon, category?, address?, note?, about?, warning?, facts? = { { label, value } }, panorama? = { src (local image), credit? } }",
		["guides"] = "read-only guides { { name, places = { placeId, ... } } }",
		["route"] = "initial ordered list of up to 25 distinct place IDs",
		["travel"] = "walk (default), bike or car",
		["directions"] = "list of { stops = { placeId, ... }, mode, steps? = { text, ... }, meters?, seconds?, points? = { lat, lon, ... } }. Only supply actual route geometry.",
		["style"] = "carto-voyager (default), carto-light or carto-dark. Does not enable tiles",
	},
	styles = {
		[".explorer-row"] = { padding = { 6, 8 }, radius = 9 },
		[".explorer-row:hover"] = { background = "list-hover" },
		[".explorer-row:selected"] = { background = "accent/12" },
		[".explorer-number"] = { background = "accent/12", color = "accent", radius = 999 },
	},
	example = {
		id = "bay", title = "San Francisco",
		places = {
			{ id = "ferry", name = "Ferry Building", category = "Market", lat = 37.7955, lon = -122.3937 },
			{ id = "tower", name = "Coit Tower", category = "Landmark", lat = 37.8024, lon = -122.4058 },
			{ id = "pier", name = "Pier 39", category = "Waterfront", lat = 37.8087, lon = -122.4098 },
		},
		guides = { { name = "Waterfront", places = { "ferry", "pier" } } },
	},
	init = function(previous: State?): State
		return previous or { saved = {}, guides = {} }
	end,
	update = function(state: State, msg: any, props: Props)
		change(state, msg, props)
		return state
	end,
	build = function(props: Props, state: State)
		return build(props, state)
	end,
}
