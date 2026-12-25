-- Groups as big circles, each packed with a bubble per thing in it, and the
-- links between them. Where everything sits comes from the data alone, so
-- the same groups always draw the same map; the instance keeps only how it
-- is viewed (`view`, nil while it is fitted) and the pan under way.

type Bubble = {
	id: string,
	label: string?,
	size: number?,
	live: boolean?,
	heat: number?,
	tooltip: string?,
}
type Group = {
	id: string,
	label: string,
	color: string?,
	note: string?,
	tooltip: string?,
	bubbles: { Bubble }?,
}
type Link = { from: string, to: string, weight: number? }
type Props = {
	id: string,
	groups: { Group },
	links: { Link }?,
	selected: string?,
	event: string?,
	controls: boolean?,
	height: number?,
}

-- A circle in world pixels.
type Disc = { x: number, y: number, r: number }
-- A place on the front of a pack: its circle and its neighbours.
type Front = { disc: Disc, next: Front, previous: Front }
type Placed = { at: Disc, discs: { Disc } }
type Layout = { groups: { Placed }, points: { [string]: Disc }, x0: number, y0: number, x1: number, y1: number }
type View = { x: number, y: number, zoom: number }
type State = { view: View?, width: number, height: number, drag: { x: number, y: number }? }

local MIN_ZOOM, MAX_ZOOM = 0.1, 6
-- The radius of the smallest and the largest bubble, and of a group's hub.
local SMALL, LARGE, HUB = 5, 21, 24
-- Between two bubbles, a group's bubbles and its ring, and two groups.
local GAP, RING, APART = 3, 22, 26
-- Over a group, for its name.
local NAME = 26
-- Groups spread this much wider than tall, as windows are.
local WIDE = 1.35
-- What one `ui.paths` takes.
local MOST_LINES = 500
local CURVE = 18
local COLORS = { "#5fb4ee", "#a78bfa", "#62c896", "#e8b445", "#e8747c", "#e8964a", "#5cc8c8", "#d48ad6" }

-- Puts `c` against both `b` and `a`.
local function against(b: Disc, a: Disc, c: Disc)
	local dx, dy = b.x - a.x, b.y - a.y
	local d2 = dx * dx + dy * dy
	if d2 <= 0 then
		c.x, c.y = a.x + a.r + c.r, a.y
		return
	end
	local a2, b2 = (a.r + c.r) ^ 2, (b.r + c.r) ^ 2
	if a2 > b2 then
		local x = (d2 + b2 - a2) / (2 * d2)
		local y = math.sqrt(math.max(0, b2 / d2 - x * x))
		c.x, c.y = b.x - x * dx - y * dy, b.y - x * dy + y * dx
	else
		local x = (d2 + a2 - b2) / (2 * d2)
		local y = math.sqrt(math.max(0, a2 / d2 - x * x))
		c.x, c.y = a.x + x * dx - y * dy, a.y + x * dy + y * dx
	end
end

local function overlap(a: Disc, b: Disc): boolean
	local reach = a.r + b.r - 1e-6
	local dx, dy = b.x - a.x, b.y - a.y
	return reach > 0 and reach * reach > dx * dx + dy * dy
end

-- How far the seam between a place on the front and the next is from the middle.
local function far(front: Front): number
	local a, b = front.disc, front.next.disc
	local both = a.r + b.r
	local x, y = (a.x * b.r + b.x * a.r) / both, (a.y * b.r + b.y * a.r) / both
	return x * x + y * y
end

local function front_of(disc: Disc): Front
	local front: any = { disc = disc }
	return front
end

-- Packs circles around the first, each against two already placed, nearest
-- to the middle (the front-chain packing of Wang et al., as d3 has it).
local function pack(discs: { Disc })
	local first, second, third = discs[1], discs[2], discs[3]
	if not first then
		return
	end
	first.x, first.y = 0, 0
	if not second then
		return
	end
	first.x, second.x, second.y = -second.r, first.r, 0
	if not third then
		return
	end
	against(second, first, third)
	local a, b, c = front_of(first), front_of(second), front_of(third)
	a.next, c.previous = b, b
	b.next, a.previous = c, c
	c.next, b.previous = a, a
	local i = 4
	while i <= #discs do
		local disc = discs[i]
		against(a.disc, b.disc, disc)
		-- The nearest on the front that is in the way, looking both ways.
		local j, k = b.next, a.previous
		local ahead, behind = b.disc.r, a.disc.r
		local hit = false
		repeat
			if ahead <= behind then
				if overlap(j.disc, disc) then
					b, hit = j, true
					break
				end
				ahead += j.disc.r
				j = j.next
			else
				if overlap(k.disc, disc) then
					a, hit = k, true
					break
				end
				behind += k.disc.r
				k = k.previous
			end
		until j == k.next
		if hit then
			a.next, b.previous = b, a
		else
			local new = front_of(disc)
			new.previous, new.next = a, b
			a.next, b.previous = new, new
			b = new
			local best, at = far(a), new.next
			while at ~= b do
				local score = far(at)
				if score < best then
					a, best = at, score
				end
				at = at.next
			end
			b = a.next
			i += 1
		end
	end
end

-- The circle around packed ones, and moves them so it is centred on 0, 0.
local function enclose(discs: { Disc }): number
	local x0, y0, x1, y1 = math.huge, math.huge, -math.huge, -math.huge
	for _, d in discs do
		x0 = math.min(x0, d.x - d.r)
		y0 = math.min(y0, d.y - d.r)
		x1 = math.max(x1, d.x + d.r)
		y1 = math.max(y1, d.y + d.r)
	end
	local cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
	local reach = 0
	for _, d in discs do
		d.x -= cx
		d.y -= cy
		reach = math.max(reach, math.sqrt(d.x * d.x + d.y * d.y) + d.r)
	end
	return reach
end

local function lay_out(groups: { Group }): Layout
	local most = 0
	for _, group in groups do
		for _, bubble in group.bubbles or {} do
			most = math.max(most, bubble.size or 1)
		end
	end
	local out: Layout = { groups = {}, points = {}, x0 = 0, y0 = 0, x1 = 1, y1 = 1 }
	local rings: { Disc } = {}
	for index, group in groups do
		-- The hub first, so the rest gather around it.
		local discs: { Disc } = { { x = 0, y = 0, r = HUB + GAP / 2 } }
		for _, bubble in group.bubbles or {} do
			local share = if most > 0 then math.max(0, bubble.size or 1) / most else 0
			table.insert(discs, { x = 0, y = 0, r = SMALL + (LARGE - SMALL) * math.sqrt(share) + GAP / 2 })
		end
		pack(discs)
		local ring = enclose(discs) + RING
		rings[index] = { x = 0, y = 0, r = ring + APART / 2 + NAME / 2 }
		out.groups[index] = { at = { x = 0, y = 0, r = ring }, discs = discs }
	end
	-- The largest group in the middle.
	local order: { Disc } = table.clone(rings)
	table.sort(order, function(a: Disc, b: Disc)
		return a.r > b.r
	end)
	pack(order)
	local x0, y0, x1, y1 = math.huge, math.huge, -math.huge, -math.huge
	for index, group in groups do
		local placed = out.groups[index]
		local at = placed.at
		at.x, at.y = rings[index].x * WIDE, rings[index].y
		x0 = math.min(x0, at.x - at.r)
		y0 = math.min(y0, at.y - at.r - NAME)
		x1 = math.max(x1, at.x + at.r)
		y1 = math.max(y1, at.y + at.r)
		for n, disc in placed.discs do
			disc.x += at.x
			disc.y += at.y
			disc.r -= GAP / 2
			local bubble = n > 1 and group.bubbles and group.bubbles[n - 1]
			out.points[if bubble then bubble.id else group.id] = disc
		end
	end
	if #groups > 0 then
		out.x0, out.y0, out.x1, out.y1 = x0, y0, x1, y1
	end
	return out
end

-- The last layout: panning, picking and what is live move nothing, so only
-- other groups, bubbles or sizes lay the map out again.
local kept: { key: string, layout: Layout }? = nil

local function layout_of(groups: { Group }): Layout
	local parts: { string } = {}
	for _, group in groups do
		table.insert(parts, `\1{group.id}`)
		for _, bubble in group.bubbles or {} do
			table.insert(parts, `{bubble.id}\2{bubble.size or 1}`)
		end
	end
	local key = table.concat(parts, "\0")
	if kept and kept.key == key then
		return kept.layout
	end
	local layout = lay_out(groups)
	kept = { key = key, layout = layout }
	return layout
end

-- How the map is viewed: as the user left it, or fitted to the box.
local function view_of(state: State, layout: Layout): View
	if state.view then
		return state.view
	end
	local w, h = layout.x1 - layout.x0, layout.y1 - layout.y0
	local zoom = math.clamp(math.min((state.width - 32) / w, (state.height - 32) / h), MIN_ZOOM, 1.6)
	return {
		zoom = zoom,
		x = (layout.x0 + layout.x1) / 2 - state.width / 2 / zoom,
		y = (layout.y0 + layout.y1) / 2 - state.height / 2 / zoom,
	}
end

-- `view` zoomed by `by`, the point under `px`, `py` staying where it is.
local function zoomed(view: View, by: number, px: number, py: number): View
	local zoom = math.clamp(view.zoom * by, MIN_ZOOM, MAX_ZOOM)
	return {
		zoom = zoom,
		x = view.x + px / view.zoom - px / zoom,
		y = view.y + py / view.zoom - py / zoom,
	}
end

local function curve(ax: number, ay: number, bx: number, by: number): { number }
	-- Bent to one side by a part of its length.
	local mx, my = (ax + bx) / 2 - (by - ay) * 0.16, (ay + by) / 2 + (bx - ax) * 0.16
	local points: { number } = {}
	for step = 0, CURVE do
		local t = step / CURVE
		local u = 1 - t
		table.insert(points, u * u * ax + 2 * u * t * mx + t * t * bx)
		table.insert(points, u * u * ay + 2 * u * t * my + t * t * by)
	end
	return points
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

local function draw(props: Props, state: State): { any }
	local layout = layout_of(props.groups)
	local v = view_of(state, layout)
	local z, W, H = v.zoom, state.width, state.height

	-- What the selection is part of: its group, and what it links to.
	local selected = props.selected
	local near: { [string]: boolean } = {}
	if selected then
		near[selected] = true
		for _, link in props.links or {} do
			if link.from == selected or link.to == selected then
				near[link.from], near[link.to] = true, true
			end
		end
	end

	local function shows(x: number, y: number, r: number): boolean
		return x + r >= 0 and y + r >= 0 and x - r <= W and y - r <= H
	end

	local rings: { any }, spokes: { any }, dots: { any }, names: { any } = {}, {}, {}, {}
	for index, group in props.groups do
		local placed = layout.groups[index]
		local color = group.color or COLORS[(index - 1) % #COLORS + 1]
		local gx, gy, gr = (placed.at.x - v.x) * z, (placed.at.y - v.y) * z, placed.at.r * z
		if shows(gx, gy, gr + NAME) then
			local within = selected == nil or near[group.id] == true
			local live = false
			for _, bubble in group.bubbles or {} do
				within = within or near[bubble.id] == true
				live = live or bubble.live == true
			end
			local fade = if within then 1 else 0.35
			table.insert(rings, ui.row {
				class = "cluster-map-ring",
				selected = selected == group.id,
				float = { left = gx - gr, top = gy - gr },
				width = gr * 2,
				height = gr * 2,
				msg = { pick = group.id },
				accessibility_label = group.label,
				tooltip = group.tooltip,
			})
			table.insert(names, ui.row {
				float = { left = gx - math.max(gr, 90), top = gy - gr - 24 },
				width = math.max(gr, 90) * 2,
				justify = "center",
				style = { opacity = fade },
				ui.text {
					if group.note then `{group.label}  {group.note}` else group.label,
					class = if live or selected == group.id then "cluster-map-name cluster-map-name-live" else "cluster-map-name",
					truncate = true,
				},
			})
			local hub = placed.discs[1]
			local hx, hy = (hub.x - v.x) * z, (hub.y - v.y) * z
			local lines: { any } = {}
			for n, disc in placed.discs do
				local bubble = n > 1 and (group.bubbles :: { Bubble })[n - 1] or nil
				local x, y, r = (disc.x - v.x) * z, (disc.y - v.y) * z, disc.r * z
				if r >= 0.75 and shows(x, y, r + 5) then
					local id = if bubble then bubble.id else group.id
					local on = bubble and bubble.live == true
					local picked = selected == id
					-- A hub always stands out; a bubble by how lately it was at work.
					local heat = if bubble then math.clamp(bubble.heat or 0.2, 0, 1) else 0.6
					local alpha = if on or picked then 100 else math.floor((18 + heat * 62) * fade)
					if bubble then
						table.insert(lines, {
							points = { hx, hy, x, y },
							stroke = if on then 1.5 else 1,
							color = if on then color else `{color}/{math.floor(30 * fade)}`,
						})
					end
					if on or picked then
						table.insert(dots, ui.row {
							float = { left = x - r - 5, top = y - r - 5 },
							width = r * 2 + 10,
							height = r * 2 + 10,
							style = { background = `{color}/30`, radius = 999 },
						})
					end
					table.insert(dots, ui.row {
						class = "cluster-map-dot",
						float = { left = x - r, top = y - r },
						width = r * 2,
						height = r * 2,
						style = { background = `{color}/{alpha}` },
						msg = { pick = id },
						tooltip = if bubble then bubble.tooltip or bubble.label else group.tooltip or group.label,
						accessibility_label = if bubble then bubble.label or bubble.id else `{group.label}, the middle`,
					})
					if bubble and bubble.label and (on or picked) then
						-- At its left near the right edge, where it would be cut.
						table.insert(names, ui.row {
							class = "cluster-map-tag",
							float = if x > W * 0.7 then { right = W - x + r + 8, top = y - 10 } else { left = x + r + 8, top = y - 10 },
							ui.text { bubble.label, wrap = false },
						})
					end
				end
			end
			if #lines > 0 then
				table.insert(spokes, lines_layer(lines))
			end
		end
	end

	local links: { any } = {}
	for _, link in props.links or {} do
		local a, b = layout.points[link.from], layout.points[link.to]
		if a and b and a ~= b then
			local on = selected ~= nil and (link.from == selected or link.to == selected)
			local weight = math.clamp(link.weight or 0.5, 0, 1)
			local alpha = if on then 90 elseif selected then 12 else math.floor(28 + weight * 34)
			table.insert(links, {
				points = curve((a.x - v.x) * z, (a.y - v.y) * z, (b.x - v.x) * z, (b.y - v.y) * z),
				stroke = 1 + weight * 2,
				color = `foreground/{alpha}`,
			})
		end
	end
	local function layer(children: { any }): any
		return ui.column { float = "fill", gap = "none", table.unpack(children) }
	end
	-- A layer for each, always there, so nothing moves in the tree as the
	-- map pans and a press is still followed to its end.
	return {
		layer(rings),
		layer(spokes),
		layer(dots),
		lines_layer(links),
		layer(names),
	}
end

local function tool(icon: string, tooltip: string, msg: any): any
	return ui.row {
		class = "cluster-map-tool",
		width = 28,
		height = 26,
		align = "center",
		justify = "center",
		msg = msg,
		tooltip = tooltip,
		ui.icon { name = icon :: any, size = "small" },
	}
end

return component {
	title = "Cluster Map",
	category = "Data",
	icon = "orbit",
	description = "Groups as big circles packed with a bubble for each thing in them, joined to a hub, with curved links between groups; what is live glows and is named. It pans, zooms and fits.",
	when = "Many things (tens to hundreds) in a few groups, where how much, how lately and what touches what matter more than exact figures: the work of agents by project, files by module, people by team. The same data always draws the same map. For parts of a system and what flows between them use `system-map`; for exact figures use `table` or `bar-chart`; for a diagram someone edits use `diagram-board`.",
	props = {
		["id"] = "the instance's id (its pan and zoom are kept under it)",
		["groups"] = "{ id, label, color?, note? (after the label, such as how many are live), tooltip?, bubbles = { { id, label?, size? (any unit: its area), live? (it glows and shows its label), heat? (0 to 1: how strong its colour is, such as how lately it was at work), tooltip? } } }: each also has a hub, its middle, with the group's id. Ids are unique over all groups; some 800 bubbles in all",
		["links"] = "{ from, to, weight? (0 to 1) }: curves between two bubbles or groups, by id",
		["selected"] = "the id of the group or bubble picked: what it links to stays, the rest fades",
		["event"] = 'key of the message a click sends to what draws it, default "select": { select = id }',
		["controls"] = "false hides the zoom buttons",
		["height"] = "pixels (default: fill the parent)",
	},
	styles = {
		[".cluster-map"] = { clip = true },
		[".cluster-map-ring"] = { border = "all", border_color = "muted-foreground/35", radius = 999 },
		[".cluster-map-ring:hover"] = { border_color = "muted-foreground" },
		[".cluster-map-ring:selected"] = { border_color = "foreground/70" },
		[".cluster-map-dot"] = { radius = 999 },
		[".cluster-map-dot:hover"] = { opacity = 0.75 },
		[".cluster-map-name"] = { size = 12, weight = "medium", color = "muted-foreground" },
		[".cluster-map-name-live"] = { color = "foreground", weight = "semibold" },
		[".cluster-map-tag"] = { background = "background/85", radius = 4, padding = { 1, 5 }, size = 12 },
		[".cluster-map-tools"] = { background = "background", border = "all", border_color = "border", radius = 8, padding = 2 },
		[".cluster-map-tool"] = { radius = 6, color = "muted-foreground" },
		[".cluster-map-tool:hover"] = { background = "list-hover", color = "foreground" },
	},
	example = {
		id = "example",
		height = 320,
		selected = "docs-2",
		groups = {
			{
				id = "docs",
				label = "Docs",
				note = "1",
				bubbles = {
					{ id = "docs-1", label = "Guide", size = 9, heat = 0.4 },
					{ id = "docs-2", label = "API pages", size = 5, live = true },
					{ id = "docs-3", label = "Typos", size = 1 },
					{ id = "docs-4", label = "Search", size = 3 },
				},
			},
			{
				id = "app",
				label = "App",
				bubbles = {
					{ id = "app-1", label = "Sign-in", size = 12, heat = 0.9 },
					{ id = "app-2", label = "Settings", size = 6 },
					{ id = "app-3", label = "Crash at launch", size = 2, heat = 0.6 },
					{ id = "app-4", label = "Icons", size = 2 },
					{ id = "app-5", label = "Sync", size = 7, heat = 0.3 },
				},
			},
		},
		links = { { from = "docs-2", to = "app-1", weight = 0.8 }, { from = "docs", to = "app", weight = 0.3 } },
	},
	usage = [[local cluster_map = use "cluster-map"

cluster_map {
	id = "work", selected = state.picked,
	groups = {
		{ id = "docs", label = "Docs", color = "#5fb4ee", bubbles = {
			{ id = "t1", label = "API pages", size = 5, live = true },
			{ id = "t2", label = "Typos", size = 1, heat = 0.2 },
		} },
		{ id = "app", label = "App", bubbles = { { id = "t3", label = "Sign-in", size = 12 } } },
	},
	links = { { from = "t1", to = "t3", weight = 0.8 } }, -- a group's id is its middle
}
-- update: msg.select is the group's or bubble's id]],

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
		elseif msg.pick then
			return state, { { to = "parent", msg = { [props.event or "select"] = msg.pick } } }
		elseif msg.fit then
			state.view = nil
		elseif msg.zoom_by then
			state.view = zoomed(view_of(state, layout_of(props.groups)), msg.zoom_by, state.width / 2, state.height / 2)
		elseif msg.wheel then
			local view = view_of(state, layout_of(props.groups))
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
				local view = view_of(state, layout_of(props.groups))
				state.drag = { x = view.x, y = view.y }
			elseif msg.phase == "move" and state.drag and math.abs(msg.dx) + math.abs(msg.dy) > 3 then
				local zoom = view_of(state, layout_of(props.groups)).zoom
				state.view = { zoom = zoom, x = state.drag.x - msg.dx / zoom, y = state.drag.y - msg.dy / zoom }
			elseif msg.phase == "up" then
				state.drag = nil
			end
		end
		return state
	end,

	build = function(props: Props, state: State)
		local ready = state.width > 0 and state.height > 0
		return ui.column {
			class = "cluster-map",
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
			props.controls ~= false and ui.row {
				class = "cluster-map-tools",
				float = { at = "bottom-right", inset = 12 },
				gap = "none",
				tool("minus", "Zoom out", { zoom_by = 0.8 }),
				tool("maximize-2", "Fit", { fit = true }),
				tool("plus", "Zoom in", { zoom_by = 1.25 }),
			},
		}
	end,
}
