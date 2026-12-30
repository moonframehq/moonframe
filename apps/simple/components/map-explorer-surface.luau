-- North-up overview. No tile node exists until the user enables street maps.
-- Work in a local equirectangular projection around the first pin so a trip
-- across the antimeridian does not put its two ends a world apart.
type Props = {
	pins: { any },
	width: number?,
	height: number?,
	points: { number }?,
}

local function project(props: Props): (number, number) -> (number, number)
	local first = props.pins[1]
	local factor = math.max(0.01, math.cos(math.rad(first.lat)))
	local function east(lon: number): number
		return ((lon - first.lon + 180) % 360 - 180) * factor
	end
	local west, right, south, north = 0, 0, first.lat, first.lat
	local function include(lat: number, lon: number)
		local x = east(lon)
		west, right = math.min(west, x), math.max(right, x)
		south, north = math.min(south, lat), math.max(north, lat)
	end
	for _, pin in props.pins do
		include(pin.lat, pin.lon)
	end
	local points = props.points or {}
	for i = 1, #points, 2 do
		include(points[i], points[i + 1])
	end
	local w, h = math.max(1, props.width or 500), math.max(1, props.height or 400)
	local scale = 0.8 / math.max((right - west) / w, (north - south) / h, 1e-10)
	return function(lat: number, lon: number): (number, number)
		return 0.5 + (east(lon) - (west + right) / 2) * scale / w, 0.5 - (lat - (north + south) / 2) * scale / h
	end
end

-- ui.paths takes pixel positions, at most 200 vertices per stroke. Share
-- the last vertex across strokes rather than simplifying a supplied path.
local function trace(props: Props, position: (number, number) -> (number, number)): Element?
	local w, h, points = props.width, props.height, props.points
	if not w or not h or not points then
		return nil
	end
	local paths: { Polyline } = {}
	local stroke: { number } = {}
	for i = 1, #points, 2 do
		local x, y = position(points[i], points[i + 1])
		table.insert(stroke, x * w)
		table.insert(stroke, y * h)
		if #stroke == 400 or i == #points - 1 then
			table.insert(paths, { points = stroke, stroke = 4, color = "accent" })
			stroke = { x * w, y * h }
		end
	end
	return ui.row { float = "fill", ui.paths { paths = paths } }
end

-- Place names towards the middle. Reserve space for the neighbouring
-- markers first, including ones that are drawn later.
local function caption(name: string, x: number, y: number, w: number, h: number, boxes: { any }): Element?
	local span = math.min(142, math.floor(w / 2) - 30)
	if span < 60 then
		return nil
	end
	local left = if x > 0.5 then -span - 21 else 21
	local a, b = x * w + left, y * h - 12
	for _, other in boxes do
		if a < other.right and a + span > other.left and b < other.bottom and b + 24 > other.top then
			return nil
		end
	end
	table.insert(boxes, { left = a, right = a + span, top = b, bottom = b + 24 })
	return ui.row {
		float = { left = left, top = -12 }, width = span, height = 24,
		justify = if x > 0.5 then "end" else "start", align = "center",
		ui.text { name, class = "explorer-caption", truncate = true, size = "small", weight = "medium" },
	}
end

local function marker(pin: any, x: number, y: number, label: Element?): Element
	local side = if pin.selected then 34 else 28
	return ui.row {
		area = { left = x, top = y }, width = 0, height = 0,
		label,
		ui.row {
			float = { left = -side / 2, top = -side / 2 },
			class = "explorer-pin", selected = pin.selected,
			width = side, height = side, align = "center", justify = "center",
			msg = pin.msg, tooltip = pin.name, accessibility_label = `Pin · {pin.name}`,
			ui.text { pin.label, size = "small", weight = "semibold" },
		},
	}
end

local function build(props: Props): Element
	local layers: { Element } = {}
	for i = 1, 7 do
		table.insert(layers, ui.row { class = "explorer-grid", area = { left = i / 8, top = 0, height = 1 }, width = 1 })
		table.insert(layers, ui.row { class = "explorer-grid", area = { left = 0, top = i / 8, width = 1 }, height = 1 })
	end
	if #props.pins > 0 then
		local position = project(props)
		local line = trace(props, position)
		if line then
			table.insert(layers, line)
		end
		local w, h = props.width or 0, props.height or 0
		local boxes = {}
		for _, pin in props.pins do
			local x, y = position(pin.lat, pin.lon)
			table.insert(boxes, { left = x * w - 18, right = x * w + 18, top = y * h - 18, bottom = y * h + 18 })
		end
		local selected
		for _, pin in props.pins do
			local x, y = position(pin.lat, pin.lon)
			local mark = marker(pin, x, y, caption(pin.name, x, y, w, h, boxes))
			if pin.selected then
				selected = mark
			else
				table.insert(layers, mark)
			end
		end
		if selected then
			table.insert(layers, selected)
		end
	else
		table.insert(layers, ui.text { "No pins in this view", tone = "muted" })
	end
	return ui.column {
		class = "explorer-grid-bg", grow = true, align = "center", justify = "center",
		ui.row { float = "fill", scroll = "both", scrollbar = false, measure = { plot = true } },
		ui.row {
			float = { top = 10, right = 10 }, gap = "small", align = "center",
			ui.icon { name = "arrow-up", tone = "muted", size = "small" },
			ui.text { "N", size = "small", tone = "muted", weight = "semibold" },
		},
		table.unpack(layers),
	}
end

return component {
	title = "Map Explorer Overview",
	category = "Simple",
	icon = "map-pin",
	description = "Local coordinate overview for map-explorer with clickable pins and optional supplied geometry.",
	when = "Used internally by map-explorer.",
	props = {
		["pins"] = "numbered places in the current view",
		["points"] = "optional verified route geometry",
		["width"] = "measured width",
		["height"] = "measured height",
	},
	styles = {
		[".explorer-caption"] = { background = "card/90", padding = { 2, 6 }, radius = 5 },
		[".explorer-grid-bg"] = { background = "#148b9e10", radius = 12, clip = true },
		[".explorer-grid"] = { background = "#148b9e22" },
		[".explorer-pin"] = { background = "#0b7886", color = "#ffffff", radius = 999, border = "all", border_color = "card", shadow = "0 2px 6px #00000020" },
		[".explorer-pin:hover"] = { background = "#075c68", border_color = "accent" },
		[".explorer-pin:selected"] = { background = "#2563eb", color = "#ffffff", border_color = "card" },
	},
	example = { pins = { { name = "Start", label = "1", lat = 40, lon = -75, selected = true }, { name = "End", label = "2", lat = 41, lon = -74 } } :: { any } },
	build = function(props: Props) return build(props) end,
}
