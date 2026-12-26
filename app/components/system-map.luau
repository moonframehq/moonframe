-- The places a system runs in, as boxes in columns, the parts in each as
-- cards two to a row, and lines between cards that keep to the gutters: a
-- line never crosses a card. The caller names things and says what talks to
-- what; where everything goes is worked out here, in world pixels. The
-- instance keeps only how it is viewed (`view`, nil until the user moves it)
-- and which note is open.

local map_notes = use "map-notes"

type Item = {
	id: string,
	title: string,
	detail: string?,
	icon: string?,
	tone: string?,
	store: boolean?,
	wide: boolean?,
	points: { number }?,
	value: string?,
	reading: string?,
	tooltip: string?,
}
type Section = { title: string?, items: { Item } }
type Place = { id: string, title: string, note: string?, column: number?, off: boolean?, sections: { Section }? }
type Link = { from: string, to: string, kind: string?, note: string? }
type Note = { id: string, text: string, title: string? }
type Loop = { id: string, items: { string } }
type Props = {
	id: string,
	places: { Place },
	links: { Link }?,
	loops: { Loop }?,
	notes: { Note }?,
	open_notes: boolean?,
	selected: string?,
	columns: number?,
	legend: { [string]: string }?,
	event: string?,
	controls: boolean?,
	height: number?,
}

-- A card's box. `side` is where it sits in its row, `below` the free line
-- under that row, which a line may run along.
type Box = { x: number, y: number, w: number, h: number, side: string, column: number, below: number, place: number }
type Frame = { x: number, y: number, w: number, h: number }
type Title = { text: string, x: number, y: number }
type Layout = {
	frames: { Frame },
	titles: { Title },
	boxes: { [string]: Box },
	columns: number,
	-- By column (from 1), the y of each gap a line may cross it at, top first.
	gaps: { { number } },
	w: number,
	h: number,
}
type Route = { points: { number }, link: Link }
type View = { x: number, y: number, zoom: number }
type State = { view: View?, width: number, height: number, drag: { x: number, y: number }?, note: string? }

local MIN_ZOOM, MAX_ZOOM = 0.15, 3
local CARD, ROW, CHART = 172, 54, 34
-- Between two cards of a row, wide enough for an arrow and what turns there,
-- and between two rows.
local ACROSS, GAP = 24, 16
local PAD, HEAD, TITLE = 14, 36, 22
local FRAME = CARD * 2 + ACROSS + PAD * 2
-- Between two columns of places, and between two places in a column.
local GUTTER, APART = 76, 44
-- What leaves a card and what reaches it, this far over and under its middle.
local PORT = 6
-- The least zoom at which a card reads well.
local READ = 0.62
local GRID = 28
local DASHES: { [string]: { number } } = { dashed = { 8, 5 }, dotted = { 2, 4 } }
-- What one `ui.paths` takes.
local MOST_LINES = 500
-- What a card shows in place of its dot when its figure can't be trusted.
local READINGS: { [string]: string } = { old = "clock", failed = "unplug" }
-- The same, for who hears the card.
local SPOKEN: { [string]: string } = { old = "old reading", failed = "can't be read" }
local KINDS = { "main", "line", "dashed", "dotted" }

local function lay_out(props: Props, width: number): Layout
	-- As many columns as can be read in that width, up to three.
	local fit = math.floor((width / READ - GUTTER) / (FRAME + GUTTER))
	local count = math.max(1, props.columns or math.min(3, #props.places, fit))
	for _, place in props.places do
		count = math.max(count, (place.column or 0) + 1)
	end
	local ends: { number }, gaps: { { number } } = {}, {}
	for column = 1, count do
		ends[column], gaps[column] = 0, { -APART / 2 }
	end
	local out: Layout = { frames = {}, titles = {}, boxes = {}, columns = count, gaps = gaps, w = 0, h = 0 }
	for index, place in props.places do
		-- Where it is told to go, or the shortest column so far.
		local column = if place.column then math.max(0, math.floor(place.column)) + 1 else 1
		if not place.column then
			for other = 2, count do
				if ends[other] < ends[column] then
					column = other
				end
			end
		end
		local left, top = GUTTER + (column - 1) * (FRAME + GUTTER), ends[column]
		local y = top + HEAD
		for _, section in place.sections or {} do
			if section.title then
				table.insert(out.titles, { text = section.title, x = left + PAD, y = y })
				y += TITLE
			end
			local items, i = section.items, 1
			while i <= #items do
				local first = items[i]
				local second = if first.wide then nil else items[i + 1]
				if second and second.wide then
					second = nil
				end
				local tall = ROW + (if first.points or (second and second.points) then CHART else 0)
				local below = y + tall + GAP / 2
				local function put(item: Item, x: number, w: number, side: string)
					out.boxes[item.id] = { x = x, y = y, w = w, h = tall, side = side, column = column, below = below, place = index }
				end
				if first.wide then
					put(first, left + PAD, CARD * 2 + ACROSS, "wide")
				else
					put(first, left + PAD, CARD, "left")
					if second then
						put(second, left + PAD + CARD + ACROSS, CARD, "right")
					end
				end
				y += tall + GAP
				i += if second then 2 else 1
			end
		end
		out.frames[index] = { x = left, y = top, w = FRAME, h = y - top }
		ends[column] = y + APART
		table.insert(gaps[column], y + APART / 2)
		out.h = math.max(out.h, y)
	end
	out.w = count * (FRAME + GUTTER) + GUTTER
	return out
end

-- Every line, from card to card. Those from one card of one kind share a
-- lane in each gutter, so they leave as one line and part where they turn.
local function route(links: { Link }, layout: Layout): { Route }
	local lanes: { { [string]: number } }, used: { number } = {}, {}
	for gutter = 1, layout.columns + 1 do
		lanes[gutter], used[gutter] = {}, 0
	end
	-- The gutter at a column's left has its number, the one at its right the next.
	local function sides(a: Box, b: Box): (number, number)
		if a.column < b.column then
			return a.column + 1, b.column
		elseif a.column > b.column then
			return a.column, b.column + 1
		end
		local gutter = if a.side == "right" or b.side == "right" then a.column + 1 else a.column
		return gutter, gutter
	end
	local function key(link: Link): string
		return `{link.from}\0{link.kind or "line"}`
	end
	-- Two cards side by side, or one right over the other, need no gutter.
	local function short(a: Box, b: Box): { number }?
		if a.place ~= b.place then
			return nil
		end
		if a.y == b.y then
			local y = a.y + a.h / 2
			return if a.x < b.x then { a.x + a.w, y, b.x, y } else { a.x, y, b.x + b.w, y }
		end
		local x = math.max(a.x, b.x) + math.min(a.w, b.w) / 2
		if a.x < b.x + b.w and b.x < a.x + a.w then
			if b.y - (a.y + a.h) == GAP then
				return { x, a.y + a.h, x, b.y }
			elseif a.y - (b.y + b.h) == GAP then
				return { x, a.y, x, b.y + b.h }
			end
		end
		return nil
	end
	for _, link in links do
		local a, b = layout.boxes[link.from], layout.boxes[link.to]
		if a and b and a ~= b and not short(a, b) then
			local from, to = sides(a, b)
			for gutter = math.min(from, to), math.max(from, to) do
				if not lanes[gutter][key(link)] then
					used[gutter] += 1
					lanes[gutter][key(link)] = used[gutter]
				end
			end
		end
	end
	local function lane(link: Link, gutter: number): number
		-- Room at the right for the arrowheads of what enters there.
		local step = math.min(9, (GUTTER - 36) / math.max(1, used[gutter]))
		return (gutter - 1) * (FRAME + GUTTER) + 18 + ((lanes[gutter][key(link)] or 1) - 0.5) * step
	end
	-- From a card's edge to the height it goes on at in that gutter. A card
	-- that is not beside it goes round its neighbour, under their row.
	local function port(box: Box, gutter: number, shift: number): ({ number }, number)
		local y = box.y + ROW / 2 + shift
		local right = gutter == box.column + 1
		if box.side == "wide" or (box.side == "right") == right then
			return { if right then box.x + box.w else box.x, y }, y
		end
		local edge = if right then box.x + box.w else box.x
		local middle = if right then edge + ACROSS / 2 else edge - ACROSS / 2
		return { edge, y, middle, y, middle, box.below }, box.below
	end
	local out: { Route } = {}
	for _, link in links do
		local a, b = layout.boxes[link.from], layout.boxes[link.to]
		if a and b and a ~= b then
			local points = short(a, b)
			if not points then
				local from, to = sides(a, b)
				local start, level = port(a, from, -PORT)
				local finish, last = port(b, to, PORT)
				local line = start
				local function go(x: number, y: number)
					table.insert(line, x)
					table.insert(line, y)
				end
				go(lane(link, from), level)
				local step = if to > from then 1 else -1
				local gutter = from
				while gutter ~= to do
					-- Over the column between, at the gap nearest to where it is going.
					local column = if step == 1 then gutter else gutter - 1
					local best = layout.gaps[column][1]
					for _, y in layout.gaps[column] do
						if math.abs(y - last) < math.abs(best - last) then
							best = y
						end
					end
					local shift = ((lanes[gutter][key(link)] or 1) % 5 - 2) * 5
					go(lane(link, gutter), best + shift)
					gutter += step
					go(lane(link, gutter), best + shift)
				end
				go(lane(link, to), last)
				for i = #finish - 1, 1, -2 do
					go(finish[i], finish[i + 1])
				end
				points = line
			end
			table.insert(out, { points = points :: { number }, link = link })
		end
	end
	return out
end

-- How it is viewed: as the user left it; else as wide as the box, from the
-- top when it is taller.
local function view_of(state: State, layout: Layout): View
	if state.view then
		return state.view
	end
	local zoom = math.clamp(state.width / layout.w, 0.4, 1)
	local tall = layout.h * zoom + 80 > state.height
	return {
		zoom = zoom,
		x = (layout.w - state.width / zoom) / 2,
		y = if tall then -44 / zoom else (layout.h - state.height / zoom) / 2,
	}
end

local function whole(state: State, layout: Layout): View
	local zoom = math.clamp(math.min(state.width / layout.w, (state.height - 24) / (layout.h + APART * 2)), MIN_ZOOM, 1)
	return { zoom = zoom, x = (layout.w - state.width / zoom) / 2, y = (layout.h - state.height / zoom) / 2 }
end

local function zoomed(view: View, by: number, px: number, py: number): View
	local zoom = math.clamp(view.zoom * by, MIN_ZOOM, MAX_ZOOM)
	return { zoom = zoom, x = view.x + px / view.zoom - px / zoom, y = view.y + py / view.zoom - py / zoom }
end

-- A picked id's cards, what each says while it is picked, and which lines
-- are part of it.
local function focus(props: Props): ({ [string]: boolean }?, { [string]: string }, (Link) -> boolean)
	local selected = props.selected
	local notes: { [string]: string } = {}
	if not selected then
		return nil, notes, function()
			return false
		end
	end
	local near: { [string]: boolean } = {}
	for _, loop in props.loops or {} do
		if loop.id == selected then
			for _, id in loop.items do
				near[id] = true
			end
			return near, notes, function(link)
				return near[link.from] == true and near[link.to] == true
			end
		end
	end
	near[selected] = true
	for _, link in props.links or {} do
		if link.from == selected or link.to == selected then
			local other = if link.from == selected then link.to else link.from
			near[other] = true
			notes[other] = notes[other] or link.note
		end
	end
	return near, notes, function(link)
		return link.from == selected or link.to == selected
	end
end

-- A layer of any number of lines, in as many `ui.paths` as they take.
local function lines_layer(lines: { any }): any
	local parts: { any } = {}
	for first = 1, #lines, MOST_LINES do
		local some = table.move(lines, first, math.min(#lines, first + MOST_LINES - 1), 1, {})
		table.insert(parts, ui.column { float = "fill", gap = "none", ui.paths { paths = some } })
	end
	return ui.column { float = "fill", gap = "none", table.unpack(parts) }
end

-- The notes, over the cards that are drawn: `cards` has those, by id.
local function noted(props: Props, state: State, layout: Layout, view: View, cards: { [string]: any }): any
	local z = view.zoom
	local function seen(x: number, y: number, w: number, h: number): any
		return { x = (x - view.x) * z, y = (y - view.y) * z, w = w * z, h = h * z }
	end
	local frames: { any }, bottoms: { [number]: number } = {}, {}
	for index, frame in layout.frames do
		frames[index] = seen(frame.x, frame.y, frame.w, frame.h)
		bottoms[frame.x] = math.max(bottoms[frame.x] or 0, frames[index].y + frames[index].h)
	end
	local boxes: { any } = {}
	for id in cards do
		local box = layout.boxes[id]
		table.insert(boxes, seen(box.x, box.y, box.w, box.h))
	end
	local function card(id: string): any
		local box = cards[id] and layout.boxes[id]
		if not box then
			return nil
		end
		local out = seen(box.x, box.y, box.w, box.h)
		out.frame, out.bottom = frames[box.place], bottoms[layout.frames[box.place].x]
		out.right, out.title = box.side ~= "left", cards[id].title
		return out
	end
	local open: any = if props.open_notes then true else nil
	for n, note in props.notes or {} do
		if not open and note.id == state.note then
			open = n
		end
	end
	local place: any = map_notes {}
	return place(props.notes, card, boxes, frames, state.width, state.height, open)
end

local function draw(props: Props, state: State): { any }
	local layout = lay_out(props, state.width)
	local v = view_of(state, layout)
	local z, W, H = v.zoom, state.width, state.height
	local near, notes, lit = focus(props)
	local about: { [string]: boolean }, drawn: { [string]: Item } = {}, {}
	for _, note in props.notes or {} do
		about[note.id] = true
	end
	local function at(x: number, y: number): any
		return { left = (x - v.x) * z, top = (y - v.y) * z }
	end
	local function shows(x: number, y: number, w: number, h: number): boolean
		local left, top = (x - v.x) * z, (y - v.y) * z
		return left + w * z >= 0 and top + h * z >= 0 and left <= W and top <= H
	end
	-- Text in world pixels, as far down as the host draws it.
	local function size(pixels: number): any
		return math.clamp(pixels * z, 6, 96)
	end

	-- A dot at each corner of a grid that moves with the map.
	local grid: { any } = {}
	local step = GRID * math.clamp(z, 1, 2)
	local first = (-v.x * z) % step
	for y = (-v.y * z) % step, H, step do
		table.insert(grid, { points = { first - step, y, W, y }, stroke = 1.5, dash = { 1.5, step - 1.5 }, color = "muted-foreground/30" })
	end

	local frames: { any }, cards: { any } = {}, {}
	for index, place in props.places do
		local frame = layout.frames[index]
		if shows(frame.x, frame.y, frame.w, frame.h) then
			table.insert(frames, ui.row {
				class = if place.off then "system-map-place system-map-off" else "system-map-place",
				float = at(frame.x, frame.y),
				width = frame.w * z,
				height = frame.h * z,
				align = "start",
				style = { radius = 14 * z, padding = { 10 * z, PAD * z } },
				ui.text { place.title, weight = "semibold", size = size(14), truncate = true },
				ui.spacer(),
				place.note and ui.text { place.note, tone = "muted", size = size(12), wrap = false },
			})
		end
		for _, section in place.sections or {} do
			for _, item in section.items do
				local box = layout.boxes[item.id]
				if shows(box.x, box.y, box.w, box.h) then
					drawn[item.id] = item
					local old, failed = item.reading == "old", item.reading == "failed"
					local tone = if failed then "danger" elseif old then nil elseif item.tone == "warning" or item.tone == "danger" or item.tone == "success" or item.tone == "accent" then item.tone else nil
					local detail = notes[item.id] or item.detail
					local class = "system-map-card"
					if item.store then
						class ..= " system-map-store"
					end
					if tone == "warning" or tone == "danger" then
						class ..= ` system-map-{tone}`
					end
					if about[item.id] then
						class ..= " system-map-noted"
					end
					local value = if failed then "–" else item.value
					local icon = READINGS[item.reading or ""] or item.icon
					local label = if value and not failed then `{item.title} {value}` else item.title
					local spoken = SPOKEN[item.reading or ""]
					if spoken then
						label ..= `, {spoken}`
					end
					table.insert(cards, ui.column {
						class = class,
						selected = props.selected == item.id,
						float = at(box.x, box.y),
						width = box.w * z,
						height = box.h * z,
						gap = "none",
						-- An opaque card: what is dimmed is what is on it, never the
						-- line behind showing through.
						style = { radius = 9 * z, padding = { 7 * z, 10 * z } },
						msg = { pick = item.id },
						tooltip = item.tooltip,
						accessibility_label = if detail then `{label}: {detail}` else label,
						ui.column {
							grow = true,
							gap = "none",
							style = { opacity = if near and not near[item.id] then 0.35 elseif place.off then 0.6 else 1 },
							ui.row {
								align = "center",
								style = { gap = 7 * z },
								if icon or item.store
									then ui.icon { name = (icon or "database") :: any, size = size(13), tone = (tone or "muted") :: any }
									else ui.row {
										width = 7 * z,
										height = 7 * z,
										shrink = false,
										style = { radius = 999, background = tone or "muted-foreground" },
									},
								ui.text { item.title, weight = "semibold", size = size(14), truncate = true },
								value and ui.spacer(),
								value and ui.text { value, weight = "semibold", size = size(14), wrap = false, tone = (if old then "muted" elseif tone == "warning" or tone == "danger" then tone else nil) :: any },
							},
							detail and z >= 0.4 and ui.text { detail, tone = if tone == "danger" then "danger" else "muted", size = size(12.5), truncate = true },
							item.points and #item.points > 1 and not failed and ui.column {
								style = { padding = { top = 5 * z }, opacity = if old then 0.4 else 1 },
								ui.line { points = item.points, height = (CHART - 8) * z, stroke = 1.25, class = "system-map-line" },
							},
						},
					})
				end
			end
		end
	end
	local titles: { any } = {}
	for _, title in layout.titles do
		if shows(title.x, title.y, FRAME, TITLE) then
			table.insert(titles, ui.row {
				float = at(title.x, title.y),
				width = (FRAME - PAD * 2) * z,
				ui.text { title.text, tone = "muted", size = size(11.5), truncate = true },
			})
		end
	end

	-- What is picked goes over the rest.
	local faint: { any }, bright: { any } = {}, {}
	for _, route in route(props.links or {}, layout) do
		local on = lit(route.link)
		local points: { number } = {}
		for i = 1, #route.points, 2 do
			table.insert(points, (route.points[i] - v.x) * z)
			table.insert(points, (route.points[i + 1] - v.y) * z)
		end
		local kind = route.link.kind or "line"
		local into = if on then bright else faint
		table.insert(into, {
			points = points,
			radius = 8 * z,
			arrow = "end",
			stroke = if kind == "main" then 2.5 else 1,
			dash = DASHES[kind],
			color = if on then "foreground" elseif near then "muted-foreground/25" else "muted-foreground/70",
		})
	end
	local function layer(children: { any }): any
		return ui.column { float = "fill", gap = "none", table.unpack(children) }
	end
	local said = if props.notes and #props.notes > 0 then noted(props, state, layout, v, drawn) else { lines = {}, over = {} }
	-- Always the same layers, so a press is still followed as the map pans.
	return {
		ui.column { float = "fill", gap = "none", #grid > 0 and ui.paths { paths = grid } },
		layer(frames),
		layer(titles),
		lines_layer(faint),
		lines_layer(bright),
		-- Under the cards: a note's line may pass one, never hide it.
		lines_layer(said.lines),
		layer(cards),
		layer(said.over),
	}
end

local function tool(icon: string, tooltip: string, msg: any): any
	return ui.row {
		class = "system-map-tool",
		width = 28,
		height = 26,
		align = "center",
		justify = "center",
		msg = msg,
		tooltip = tooltip,
		ui.icon { name = icon :: any, size = "small" },
	}
end

local EXAMPLE_LINKS: { Link } = {
	{ from = "agent", to = "code", kind = "main", note = "gets code from Agent" },
	{ from = "agent", to = "files", note = "written by Agent" },
	{ from = "checks", to = "agent", kind = "dashed", note = "wakes Agent" },
	{ from = "code", to = "tests", kind = "main" },
}
local EXAMPLE_PLACES: { Place } = {
	{
		id = "laptop",
		title = "Laptop",
		note = "23 GB free",
		sections = {
			{
				items = {
					{ id = "agent", title = "Agent", detail = "1 thread working", tone = "success" } :: Item,
					{ id = "checks", title = "Regular checks", detail = "Every hour" },
					{ id = "files", title = "Working files", store = true },
				},
			},
		},
	},
	{
		id = "github",
		title = "GitHub",
		sections = {
			{
				title = "The app",
				items = {
					{ id = "code", title = "Code", icon = "git-branch" } :: Item,
					{ id = "tests", title = "Full tests", detail = "Last run passed" },
				},
			},
		},
	},
}

return component {
	title = "System Map",
	category = "Data",
	icon = "waypoints",
	description = "Where a system runs and what talks to what: places as boxes in columns, their parts as cards with a state and a small chart, and lines that keep clear of the cards. Picking a card or a loop lights what it touches, and notes say something about a card. It pans, zooms and fits.",
	when = "The parts of a real system by where they live (a laptop, a server, GitHub, outside services), some ten to eighty of them, and the code, data and signals between them. It places and routes everything itself. For up to ten parts on a grid you place, with moving tokens, use `flow-diagram`; for a diagram someone edits use `diagram-board`; for hundreds of like things in groups use `cluster-map`.",
	props = {
		["id"] = "the instance's id (its pan and zoom are kept under it)",
		["places"] = "{ id, title, note? (at its top right), column? (from 0; else the shortest), off? (faded: offline), sections = { { title?, items = { { id, title, detail?, icon?, tone? (success, warning, danger, accent), store? (it holds data: drawn filled), wide? (a row of its own), points? (a small line under it), value? (its figure, a string, at its top right), reading? = \"old\" | \"failed\" (the figure is not of now, or can't be read: say since when, or what to do, in `detail`), tooltip? } } } } }: items go two to a row. Ids are unique over all places",
		["links"] = '{ from, to, kind? = "main" | "line" | "dashed" | "dotted", note? }: item ids; `note` is what the card at the other end says while one of them is picked ("written by the agent")',
		["loops"] = "{ id, items = { ids } }: with a loop's id in `selected`, its cards and the lines between them are lit. The names to click are the window's own, such as `chips`",
		["notes"] = "{ id, text, title? }: something to say about up to nine cards. Each gets a numbered pin, in order; a click on it opens its words, about ten, beside the card. Say the same in the chat, by number",
		["open_notes"] = "true has the words of all notes on the map: for when no chat is beside it to say them",
		["selected"] = "the id of the item or loop picked",
		["columns"] = "how many columns of places (default: as many as can be read in its width, up to 3)",
		["legend"] = 'what each kind of line is, { main = "Code", line = "Data", dashed = "Signals", dotted = "Requests" }',
		["event"] = 'key of the message a click on a card sends to what draws it, default "select": { select = id }',
		["controls"] = "false hides the zoom buttons",
		["height"] = "pixels (default: fill the parent)",
	},
	styles = {
		[".system-map"] = { clip = true },
		[".system-map-place"] = { background = "card", border = "all", border_color = "border", gap = 8 },
		[".system-map-off"] = { background = "background" },
		[".system-map-card"] = { background = "background", border = "all", border_color = "border" },
		[".system-map-card:hover"] = { border_color = "muted-foreground" },
		[".system-map-store"] = { background = "secondary", border_color = "secondary" },
		[".system-map-warning"] = { border_color = "warning" },
		[".system-map-danger"] = { border_color = "danger" },
		[".system-map-noted"] = { border_color = "accent" },
		[".system-map-card:selected"] = { border_color = "foreground" },
		[".system-map-line"] = { color = "muted-foreground" },
		[".system-map-box"] = { background = "background", border = "all", border_color = "border", radius = 8, padding = 2 },
		[".system-map-key"] = { gap = 7, padding = { 3, 9 }, size = "small", color = "muted-foreground" },
		[".system-map-tool"] = { radius = 6, color = "muted-foreground" },
		[".system-map-tool:hover"] = { background = "list-hover", color = "foreground" },
	},
	example = {
		id = "example",
		height = 320,
		selected = "agent",
		legend = { main = "Code", line = "Data", dashed = "Signals" },
		places = EXAMPLE_PLACES,
		links = EXAMPLE_LINKS,
	},
	usage = [[local system_map = use "system-map"

system_map {
	id = "system", selected = state.picked,
	legend = { main = "Code", line = "Data", dashed = "Signals" },
	places = {
		{ id = "laptop", title = "Laptop", note = "23 GB free", sections = { { items = {
			{ id = "agent", title = "Agent", detail = "1 thread working", tone = "success" },
			{ id = "files", title = "Working files", store = true },
		} } } },
		{ id = "github", title = "GitHub", sections = { { title = "The app", items = {
			{ id = "code", title = "Code", icon = "git-branch" },
		} } } },
	},
	links = {
		{ from = "agent", to = "code", kind = "main", note = "gets code from Agent" },
		{ from = "agent", to = "files", note = "written by Agent" },
	},
	notes = { { id = "agent", text = "Waits for an answer since 10:20." } },
	loops = { { id = "ship", items = { "agent", "code" } } }, -- selected = "ship" lights it
}
-- update: msg.select is the card's id]],

	init = function(previous: any): State
		local state = if type(previous) == "table" then previous else {}
		state.width = if type(state.width) == "number" then state.width else 0
		state.height = if type(state.height) == "number" then state.height else 0
		state.drag = nil
		return state
	end,

	update = function(state: State, msg: any, props: Props)
		if type(msg) ~= "table" then
			return state
		end
		if msg.measured then
			state.width, state.height = msg.width, msg.height
			return state
		elseif msg.note then
			local note = (props.notes or {})[msg.note]
			state.note = if note and note.id ~= state.note then note.id else nil
			return state
		elseif msg.pick then
			return state, { { to = "parent", msg = { [props.event or "select"] = msg.pick } } }
		end
		local layout = lay_out(props, state.width)
		local view = view_of(state, layout)
		if msg.fit then
			state.view = whole(state, layout)
		elseif msg.zoom_by then
			state.view = zoomed(view, msg.zoom_by, state.width / 2, state.height / 2)
		elseif msg.wheel then
			local px, py = msg.x * state.width, msg.y * state.height
			if msg.zoom and msg.zoom ~= 0 then
				state.view = zoomed(view, 1 + msg.zoom, px, py)
			elseif msg.secondary then
				state.view = zoomed(view, math.exp(msg.dy * 0.004), px, py)
			else
				state.view = { zoom = view.zoom, x = view.x - msg.dx / view.zoom, y = view.y - msg.dy / view.zoom }
			end
		elseif msg.canvas then
			if msg.phase == "down" then
				state.drag = { x = view.x, y = view.y }
			elseif msg.phase == "move" and state.drag and math.abs(msg.dx) + math.abs(msg.dy) > 3 then
				state.view = { zoom = view.zoom, x = state.drag.x - msg.dx / view.zoom, y = state.drag.y - msg.dy / view.zoom }
			elseif msg.phase == "up" then
				state.drag = nil
			end
		end
		return state
	end,

	build = function(props: Props, state: State)
		local ready = state.width > 0 and state.height > 0
		local keys: { any } = {}
		for _, kind in KINDS do
			local word = props.legend and props.legend[kind]
			if word then
				table.insert(keys, ui.row {
					class = "system-map-key",
					align = "center",
					ui.paths {
						width = 22,
						height = 10,
						paths = { { points = { 0, 5, 22, 5 }, stroke = if kind == "main" then 2.5 else 1, dash = DASHES[kind], color = "foreground" } },
					},
					ui.text { word, wrap = false },
				})
			end
		end
		return ui.column {
			class = "system-map",
			grow = props.height == nil,
			height = props.height,
			gap = "none",
			scroll = true,
			measure = { measured = true },
			ui.column {
				grow = true,
				gap = "none",
				pointer = { canvas = true },
				wheel = { wheel = true },
				cursor = if state.drag then "grabbing" else nil,
				table.unpack(if ready then draw(props, state) else {}),
			},
			ui.row {
				float = { at = "bottom-right", inset = 12 },
				gap = "small",
				#keys > 0 and ui.row { class = "system-map-box", gap = "none", align = "center", table.unpack(keys) },
				props.controls ~= false and ui.row {
					class = "system-map-box",
					gap = "none",
					tool("minus", "Zoom out", { zoom_by = 0.8 }),
					tool("maximize-2", "Fit", { fit = true }),
					tool("plus", "Zoom in", { zoom_by = 1.25 }),
				},
			},
		}
	end,
}
