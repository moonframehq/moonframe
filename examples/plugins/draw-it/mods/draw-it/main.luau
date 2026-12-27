-- Draw the window you want, and the chat's agent builds it: an app of
-- Simple's activity bar (`region = "activity"`), over the whole window.
-- Rough boxes become boxes, round loops circles, straight strokes lines, and
-- the rest stays a scribble. Typing labels the shape just drawn, Tab makes it
-- a box. "Build it" puts each shape, as words and numbers in the window's own
-- points, in the chat's message box (`app:suggest`, which the user allowed as
-- they turned the plugin on); Simple shows the chat, and the user sends it.

local icon_button = use "icon-button"

type Kind = "box" | "circle" | "line" | "scribble"
-- Where a shape is, in fractions of the pad: its bounds, and for a line or a
-- scribble the points it went through, flat ({ x1, y1, x2, y2, ... }).
type Shape = { kind: Kind, x: number, y: number, w: number, h: number, points: { number }?, label: string? }
type State = {
	shapes: { Shape },
	-- The stroke being drawn, in pixels of the pad, and how large the pad is.
	live: { number }?,
	size: { w: number, h: number }?,
	selected: number?,
	undo: { { Shape } },
	-- The shape whose label is being typed: its first key was kept for Undo.
	labelling: number?,
	-- Why the last Build was refused.
	error: string?,
	-- The drawing sent, until the app takes it: a suggestion shows the chat,
	-- and this app's view with it, so only a refusal is heard back.
	sent: { Shape }?,
}

-- How wide the window drawn is said to be; its height follows the pad's.
local WIDTH = 820
-- Pixels a pointer moves before the stroke takes another point, and the
-- least a stroke goes to be more than a click.
local STEP, CLICK = 3, 8
local UNDO = 30
-- What `app:suggest` takes: the user sees all of it in their box.
local MOST = 500

local function copy_shapes(shapes: { Shape }): { Shape }
	local out: { Shape } = {}
	for index, shape in shapes do
		out[index] = table.clone(shape)
	end
	return out
end

local function remember(state: State)
	table.insert(state.undo, copy_shapes(state.shapes))
	if #state.undo > UNDO then
		table.remove(state.undo, 1)
	end
end

-- Recognising ----------------------------------------------------------

-- What a stroke is, by its points in pixels: a click (nil), or a shape in
-- fractions of the pad `w` by `h`.
local function recognise(points: { number }, w: number, h: number): Shape?
	local count = #points // 2
	if count < 2 then
		return nil
	end
	local left, top, right, bottom = math.huge, math.huge, -math.huge, -math.huge
	local length = 0
	for index = 1, count do
		local x, y = points[index * 2 - 1], points[index * 2]
		left, right = math.min(left, x), math.max(right, x)
		top, bottom = math.min(top, y), math.max(bottom, y)
		if index > 1 then
			length += math.sqrt((x - points[index * 2 - 3]) ^ 2 + (y - points[index * 2 - 2]) ^ 2)
		end
	end
	if length < CLICK then
		return nil
	end
	local wide, high = math.max(right - left, 1), math.max(bottom - top, 1)
	local gap = math.sqrt((points[1] - points[count * 2 - 1]) ^ 2 + (points[2] - points[count * 2]) ^ 2)
	local function fractions(kind: Kind, kept: { number }?): Shape
		local scaled: { number }? = nil
		if kept then
			local out: { number } = {}
			for index, value in kept do
				out[index] = value / (if index % 2 == 1 then w else h)
			end
			scaled = out
		end
		return { kind = kind, x = left / w, y = top / h, w = wide / w, h = high / h, points = scaled }
	end
	-- Straight first: a short line also ends near where it began.
	if gap / length > 0.85 then
		return fractions("line", { points[1], points[2], points[count * 2 - 1], points[count * 2] })
	end
	local largest = math.max(wide, high)
	if gap < math.max(24, largest * 0.3) and largest > 16 then
		-- Closed. How far its points are from the ellipse in its bounds, and
		-- from the nearest side of them, as fractions of the half size.
		local cx, cy, rx, ry = left + wide / 2, top + high / 2, wide / 2, high / 2
		local round, square = 0, 0
		for index = 1, count do
			local x, y = points[index * 2 - 1], points[index * 2]
			round += math.abs(math.sqrt(((x - cx) / rx) ^ 2 + ((y - cy) / ry) ^ 2) - 1)
			square += math.min(x - left, right - x, y - top, bottom - y) / math.min(rx, ry)
		end
		round, square = round / count, square / count
		if math.min(round, square) > 0.35 then
			return fractions("scribble", points)
		end
		return fractions(if round < square then "circle" else "box")
	end
	return fractions("scribble", points)
end

-- The shape under a click at `x`, `y` (fractions), the last drawn first.
local function hit(shapes: { Shape }, x: number, y: number): number?
	local reach = 0.02
	for index = #shapes, 1, -1 do
		local shape = shapes[index]
		if x >= shape.x - reach and x <= shape.x + shape.w + reach and y >= shape.y - reach and y <= shape.y + shape.h + reach then
			return index
		end
	end
	return nil
end

-- The message ------------------------------------------------------------

-- The words for the chat's box, short enough for it: the window's size, then
-- each shape, as `box "Kitchen" 82,68 328×204`.
local function describe(state: State): string
	local size = state.size or { w = WIDTH, h = WIDTH * 0.75 }
	local width, height = WIDTH, math.floor(WIDTH * size.h / size.w + 0.5)
	local function at(fraction: number, whole: number): number
		return math.floor(fraction * whole + 0.5)
	end
	local parts: { string } = {}
	for _, shape in state.shapes do
		local named = if shape.label and shape.label ~= "" then ` "{shape.label}"` else ""
		local where = `{at(shape.x, width)},{at(shape.y, height)} {at(shape.w, width)}×{at(shape.h, height)}`
		if shape.kind == "line" and shape.points then
			local p = shape.points
			where = `{at(p[1], width)},{at(p[2], height)} to {at(p[3], width)},{at(p[4], height)}`
		end
		table.insert(parts, `{shape.kind}{named} {where}`)
	end
	return `Build this chat's window from my drawing: {width}×{height} points, x right and y down from its top left. Boxes are areas, cards or buttons, circles round things, lines dividers or arrows; a label says what goes there. Make it real, in the app's style, with this layout:\n{table.concat(parts, "; ")}.`
end

-- Drawing ---------------------------------------------------------------

local function ellipse(shape: Shape, w: number, h: number): { number }
	local cx, cy = (shape.x + shape.w / 2) * w, (shape.y + shape.h / 2) * h
	local rx, ry = shape.w * w / 2, shape.h * h / 2
	local out: { number } = {}
	for step = 0, 48 do
		local angle = step / 48 * 2 * math.pi
		table.insert(out, cx + math.cos(angle) * rx)
		table.insert(out, cy + math.sin(angle) * ry)
	end
	return out
end

local function inked(state: State, w: number, h: number): ({ any }, { any })
	local paths: { any } = {}
	local marks: { any } = {}
	for index, shape in state.shapes do
		local color = if index == state.selected then "accent" else "foreground/85"
		if shape.kind == "box" then
			local left, top, right, bottom = shape.x * w, shape.y * h, (shape.x + shape.w) * w, (shape.y + shape.h) * h
			table.insert(paths, { points = { left, top, right, top, right, bottom, left, bottom, left, top }, stroke = 2.5, color = color, radius = 6 })
		elseif shape.kind == "circle" then
			table.insert(paths, { points = ellipse(shape, w, h), stroke = 2.5, color = color })
		elseif shape.points then
			local points: { number } = {}
			for at, value in shape.points do
				points[at] = value * (if at % 2 == 1 then w else h)
			end
			table.insert(paths, { points = points, stroke = 2.5, color = color, arrow = if shape.kind == "line" then "end" else nil })
		end
		if shape.label and shape.label ~= "" then
			-- A line's label sits over it, not across it.
			local over = shape.kind == "line" and 28 / h or 0
			table.insert(marks, ui.row {
				area = { left = shape.x, top = shape.y - over, width = shape.w, height = shape.h + (if over > 0 then 20 / h else 0) },
				align = "center",
				justify = "center",
				ui.text { shape.label, class = "draw-it-label", truncate = true },
			})
		end
	end
	if state.live and #state.live >= 4 then
		table.insert(paths, { points = state.live, stroke = 2.5, color = "accent" })
	end
	return paths, marks
end

return mod<<State>> {
	region = "activity",
	title = "Draw It",
	tab = { title = "Draw It", icon = "pencil" },

	styles = {
		[".draw-it"] = { padding = 16, gap = 12 },
		[".draw-it-canvas"] = { background = "card", border = "all", border_color = "border", radius = 10, clip = true },
		[".draw-it-label"] = { size = "small", weight = "semibold", padding = { 0, 4 } },
	},

	init = function(previous: State?): State
		local state: State = previous or { shapes = {}, undo = {} } :: State
		state.live, state.labelling, state.error, state.sent = nil, nil, nil, nil
		return state
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		local kind = if type(msg) == "table" then msg.msg else msg
		if type(msg) == "table" and msg.ink then
			local x, y = msg.x * msg.width, msg.y * msg.height
			if msg.phase == "down" then
				state.live = { x, y }
				state.size = { w = msg.width, h = msg.height }
			elseif msg.phase == "move" and state.live then
				local live = state.live
				if math.abs(x - live[#live - 1]) + math.abs(y - live[#live]) < STEP then
					return nil, nil
				end
				table.insert(live, x)
				table.insert(live, y)
			elseif msg.phase == "up" and state.live then
				local live, size = state.live, state.size or { w = msg.width, h = msg.height }
				table.insert(live, x)
				table.insert(live, y)
				state.live = nil
				local shape = recognise(live, size.w, size.h)
				if shape then
					remember(state)
					table.insert(state.shapes, shape)
					state.selected = #state.shapes
				else
					state.selected = hit(state.shapes, msg.x, msg.y)
				end
			else
				return nil, nil
			end
		elseif type(msg) == "table" and msg.built then
			-- Refused: the drawing comes back, with why.
			if not msg.ok and state.sent then
				state.shapes = state.sent
			end
			state.sent, state.error = nil, msg.error
		elseif kind == "label" and state.selected and state.shapes[state.selected] then
			-- All the keys typed in one label are one step to undo.
			if state.labelling ~= state.selected then
				remember(state)
				state.labelling = state.selected
			end
			state.shapes[state.selected].label = msg.value
		elseif kind == "box" and state.selected and state.shapes[state.selected] then
			remember(state)
			local shape = state.shapes[state.selected]
			shape.kind, shape.points = "box", nil
		elseif kind == "delete" and state.selected then
			remember(state)
			table.remove(state.shapes, state.selected)
			state.selected = nil
		elseif kind == "deselect" then
			state.selected = nil
		elseif kind == "undo" and #state.undo > 0 then
			state.shapes = table.remove(state.undo) :: { Shape }
			state.selected = nil
		elseif kind == "clear" and #state.shapes > 0 then
			remember(state)
			state.shapes, state.selected = {}, nil
		elseif kind == "build" and #state.shapes > 0 then
			local text = describe(state)
			if (utf8.len(text) or #text) > MOST then
				state.error = "Too much for one message: draw fewer shapes, or shorten their labels."
				return state, nil
			end
			-- In the chat's box, this drawing is done.
			state.sent, state.shapes, state.undo, state.selected, state.error = state.shapes, {}, {}, nil, nil
			return state, { { to = "app:suggest", msg = { text = text, reply = { built = true } } } }
		end
		if kind ~= "label" then
			state.labelling = nil
		end
		return state, nil
	end,

	view = function(state: State)
		local size = state.size
		local paths: { any }, marks: { any } = {}, {}
		if size then
			paths, marks = inked(state, size.w, size.h)
		end
		local selected = state.selected and state.shapes[state.selected]
		local hint = if selected
			then ui.input {
				id = `label-{state.selected}-{#state.shapes}`,
				value = selected.label or "",
				placeholder = "Type to label it. Tab makes it a box.",
				change = "label",
				submit = "deselect",
				keys = { tab = "box", escape = "deselect" },
				focus = true,
				grow = true,
			}
			else ui.row {
				grow = true,
				ui.text {
					state.error or "Draw the window. Click a shape to label it.",
					tone = if state.error then "danger" else "muted",
					size = "small",
				},
			}
		return ui.column {
			class = "draw-it",
			grow = true,
			keys = { ["secondary-z"] = "undo" },
			ui.row {
				align = "center",
				ui.row { grow = true, ui.text { "Draw a window", weight = "semibold" } },
				icon_button { icon = "undo-2", size = "small", tooltip = "Undo (⌘Z)", disabled = #state.undo == 0, msg = "undo" },
				icon_button { icon = "trash-2", size = "small", tooltip = "Delete the shape", disabled = selected == nil, msg = "delete" },
			},
			ui.column {
				class = "draw-it-canvas",
				grow = true,
				-- Always there: were it added by the press that sets `size`, the
				-- layer under it would move, and lose the stroke that began.
				ui.row { float = "fill", if size then ui.paths { width = size.w, height = size.h, paths = paths } else nil },
				ui.column { float = "fill", pointer = { ink = true }, cursor = "crosshair", table.unpack(marks) },
			},
			ui.row {
				align = "center",
				gap = "small",
				hint,
				ui.button { "Clear", small = true, variant = "ghost", disabled = #state.shapes == 0, msg = "clear" },
				ui.button {
					"Build it",
					small = true,
					variant = "primary",
					disabled = #state.shapes == 0,
					tooltip = "Puts the drawing in the chat's message box, for you to send",
					msg = "build",
				},
			},
		}
	end,
}
