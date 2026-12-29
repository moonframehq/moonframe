-- One place, over the map it is on: photos and a few words, which the
-- `places` provider looks up by its name, and what the agent found out
-- about it. A click on a photo opens it over the whole window.

local icon_button = use "icon-button"
local lightbox = use "lightbox"

type Fact = { label: string, value: string }
type Props = {
	id: string?,
	name: string,
	place: string?,
	lat: number?,
	lon: number?,
	note: string?,
	about: string?,
	warning: string?,
	facts: { Fact }?,
	link: string?,
	close: any,
	width: number?,
}

type State = {
	-- The photo shown, and whether it is open over the window.
	photo: number,
	open: boolean,
	zoom: number?,
	center: any,
}

-- What the provider keeps this place under: another place of that name, or
-- the same one moved, is looked up by itself.
local function key_of(props: Props): string
	return `{props.place or ""}:{props.lat or 0},{props.lon or 0}`
end

local function found(props: Props, app: any): any
	local places = app and app.places and app.places.found
	return places and places[key_of(props)]
end

local function open_link(url: string?): any
	return { link = url }
end

return component {
	title = "Place Card",
	category = "Simple",
	icon = "map-pin",
	description = "One place: photos and a few words looked up by its name, with its facts, a warning and a link.",
	when = "A place worth a look: a park, a trail, a sight, a town. `trip-map` draws it for a stop that has `place`, `about`, `facts` or `warning`; by itself, give it an `id`.",
	props = {
		["id"] = "an id of its own",
		["name"] = "what it is called here",
		["place"] = "the name it is known by, as an encyclopedia has it; photos and words come from it. Without it none are looked up",
		["lat"] = "where it is, which tells it from others of that name",
		["lon"] = "as `lat`",
		["note"] = "a line under the name",
		["about"] = "a sentence or two, instead of the words looked up",
		["warning"] = "what to know before going: a closure, a road, the weather",
		["facts"] = "list of { label, value }, short: hours, parking, length",
		["link"] = "the web page it is from",
		["close"] = "sent to the mod by the ×; without it there is none",
		["width"] = "in pixels (default 300)",
	},
	styles = {
		[".place-card"] = { background = "card", border = "all", border_color = "border", radius = 12, shadow = "0 4px 16px #0000001f", clip = true },
		[".place-photo"] = { background = "secondary", radius = { 11, 11, 0, 0 } },
		[".place-tool"] = { background = "#00000080", color = "#ffffff", radius = 999, padding = { 3, 8 } },
		[".place-tool:hover"] = { background = "#000000b0" },
		[".place-body"] = { padding = { 12, 14, 14, 14 }, gap = 10 },
		[".place-warning"] = { background = "warning/12", radius = 8, padding = { 8, 10 } },
		[".place-credit"] = { color = "muted-foreground" },
	},
	example = {
		id = "example",
		name = "Wilder Ranch State Park",
		note = "Old Cove Landing Trail",
		about = "Sea cliffs, coves and a flat path along the bluffs.",
		warning = "Backcountry trails are closed after the rain.",
		facts = { { label = "Trail", value = "2.5 mi, easy" }, { label = "Hours", value = "8 am to sunset" }, { label = "Parking", value = "$10" } },
	},

	init = function(previous: any, props: Props)
		local state: State = { photo = (previous and previous.photo) or 1, open = false }
		if props.place and props.lat and props.lon then
			return state, { { to = "provider:places", msg = { look = { key = key_of(props), place = props.place, lat = props.lat, lon = props.lon } } } }
		end
		return state
	end,

	update = function(state: State, msg: any)
		if msg == "open" then
			state.open = true
		elseif msg == "shut" then
			state.open = false
		elseif type(msg) ~= "table" then
			return
		elseif msg.picture then
			state.photo = msg.picture
		elseif msg.msg == "viewed" then
			state.zoom = msg.zoom
			state.center = msg.center
			return state
		elseif msg.link then
			if string.match(msg.link, "^https?://") then
				return state, { { to = "app:open", msg = msg.link } }
			end
			return
		end
		state.zoom = nil
		state.center = nil
		return state
	end,

	build = function(props: Props, state: State, app: any)
		local width = props.width or 300
		local there = found(props, app)
		local photos = (there and there.photos) or {}
		local count = #photos
		local index = math.clamp(state.photo, 1, math.max(count, 1))
		local photo = photos[index]
		local looking = there ~= nil and there.looking == true
		local about = props.about or (there and there.about)
		local link = props.link or (there and there.link)

		local close = props.close and icon_button { icon = "close", size = "small", tooltip = "Close", msg = props.close, to = "parent" }
		local picture: any = nil
		if photo or looking then
			picture = ui.column {
				class = "place-photo",
				height = 180,
				shrink = false,
				gap = "none",
				align = "center",
				justify = "center",
				msg = photo and "open",
				photo and ui.image { src = photo.src, width = width, height = 180, fit = "cover", style = { radius = { 11, 11, 0, 0 } } },
				not photo and ui.icon { name = "loader-circle", tone = "muted", spin = true },
				count > 1 and ui.row {
					float = { at = "bottom-right", inset = 8 },
					gap = "small",
					ui.row { class = "place-tool", tooltip = "Previous photo", msg = { picture = (index - 2) % count + 1 }, ui.icon { name = "chevron-left", size = "small" } },
					ui.row { class = "place-tool", align = "center", ui.text { `{index} / {count}`, size = "small" } },
					ui.row { class = "place-tool", tooltip = "Next photo", msg = { picture = index % count + 1 }, ui.icon { name = "chevron-right", size = "small" } },
				},
			}
		end

		local facts: { any } = {}
		for _, fact in props.facts or {} do
			table.insert(facts, ui.row {
				gap = "normal",
				align = "start",
				ui.row { width = 72, shrink = false, ui.text { fact.label, size = "small", tone = "muted" } },
				ui.column { grow = true, ui.text { fact.value, size = "small", wrap = true } },
			})
		end

		local pictures: { any } = {}
		for _, shot in photos do
			table.insert(pictures, { src = shot.src, title = `{props.name} · {shot.by}` })
		end

		return ui.column {
			class = "place-card",
			-- Not `width`, which would keep it from giving up height.
			max_width = width,
			gap = "none",
			picture,
			ui.column {
				class = "place-body",
				scroll = true,
				ui.row {
					align = "start",
					gap = "small",
					ui.column {
						grow = true,
						gap = "none",
						ui.text { props.name, weight = "semibold", wrap = true },
						props.note and ui.text { props.note, size = "small", tone = "muted", wrap = true },
					},
					close,
				},
				props.warning and ui.row {
					class = "place-warning",
					gap = "small",
					align = "start",
					ui.icon { name = "triangle-alert", size = "small", tone = "warning" },
					ui.column { grow = true, ui.text { props.warning, size = "small", wrap = true } },
				},
				about and ui.text { about, size = "small", wrap = true },
				#facts > 0 and ui.column { gap = "small", table.unpack(facts) },
				link and ui.row {
					gap = "small",
					align = "center",
					msg = open_link(link),
					ui.text { string.match(link, "^https?://w*%.?([^/]+)") or link, size = "small", tone = "accent", truncate = true },
				},
				photo and ui.row {
					msg = open_link(photo.page),
					tooltip = "The photo's page",
					ui.text { `Photo: {photo.by}`, size = "small", class = "place-credit", truncate = true },
				},
			},
			lightbox {
				open = state.open and count > 0,
				dismiss = "shut",
				pictures = pictures,
				index = index,
				zoom = state.zoom,
				center = state.center,
				change = "viewed",
			},
		}
	end,
}
