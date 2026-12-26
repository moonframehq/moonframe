-- Draw the window you want and the chat's agent builds it. The pen in the
-- bar (components/simple-bar) opens this pad over the app: rough boxes become boxes, round loops circles,
-- straight strokes lines, and the rest stays a scribble. Typing labels the
-- shape just drawn, Tab makes it a box. "Build it" sends the agent each shape
-- as words and numbers, in the window's own points, as its chat's prompt.
--
-- A chat that has a window shows it under the pad, as its sketch
-- (`app:window-state`): draw over a part, a loop around it or a box beside
-- it, and say what to change.
--
-- Drawn by the shell, which alone may send its chat a prompt
-- (`shell/agent-chat#talk-<seat>`): a window an agent wrote can't.

local icon_button = use "icon-button"
local ui_sketch = use "ui-sketch"

type Kind = "box" | "circle" | "line" | "scribble"
-- Where a shape is, in fractions of the pad: its bounds, and for a line or a
-- scribble the points it went through, flat ({ x1, y1, x2, y2, ... }).
type Shape = { kind: Kind, x: number, y: number, w: number, h: number, points: { number }?, label: string? }
type State = {
	open: boolean,
	shapes: { Shape },
	-- The stroke being drawn, in pixels of the pad, and how large that is.
	live: { number }?,
	size: { w: number, h: number }?,
	selected: number?,
	undo: { { Shape } },
	-- The window under the pad, as `app:window-state` drew it.
	sketch: any?,
	-- The shape whose label is being typed: its first key was kept for Undo.
	labelling: number?,
	-- The pad grew a launcher, which gets its room back if nothing is built.
	grew: boolean?,
	-- The chat and window it was drawn for: one pad serves every chat.
	drawn_for: string?,
}
type Props = { id: string?, seat: number?, mod: string?, launcher: boolean? }

-- How wide the pad is drawn, and the window it stands for when the chat has
-- none yet: about what one beside a chat is, once Simple has grown for it.
local PAD = 640
local WINDOW = { width = 820, height = 680 }
-- Pixels a pointer moves before the stroke takes another point, and the
-- least a stroke goes to be more than a click.
local STEP, CLICK = 3, 8
local UNDO = 30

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

-- The prompt ------------------------------------------------------------

local function describe(shapes: { Shape }, width: number, height: number, changing: boolean): string
	local lines = {
		if changing
			then `Change this chat's window by what I drew over it. The drawing is the window as it shows now, {width} × {height} points, x to the right and y down from its top left. A loop or circle around something means that part, and its label says what to change; a labelled box where nothing is means add that there. Keep the rest as it is.`
			else `Build the window from my drawing. It is the whole window, {width} × {height} points, x to the right and y down from its top left. Boxes are areas, panels, cards or buttons; circles round things; lines dividers or arrows; scribbles loose marks. A label says what goes there. Make it real and usable in the app's own style, not a copy of the strokes, and keep the layout.`,
		"",
	}
	for _, shape in shapes do
		local x, y = math.floor(shape.x * width + 0.5), math.floor(shape.y * height + 0.5)
		local w, h = math.floor(shape.w * width + 0.5), math.floor(shape.h * height + 0.5)
		local named = if shape.label and shape.label ~= "" then ` "{shape.label}"` else ""
		local where = `x {x}, y {y}, {w} × {h}`
		if shape.kind == "line" and shape.points then
			local p = shape.points
			where = `from {math.floor(p[1] * width + 0.5)}, {math.floor(p[2] * height + 0.5)} to {math.floor(p[3] * width + 0.5)}, {math.floor(p[4] * height + 0.5)}`
		end
		table.insert(lines, `- {shape.kind}{named}: {where}`)
	end
	return table.concat(lines, "\n")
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
				ui.text { shape.label, class = "doodle-label", truncate = true },
			})
		end
	end
	if state.live and #state.live >= 4 then
		table.insert(paths, { points = state.live, stroke = 2.5, color = "accent" })
	end
	return paths, marks
end

return component {
	title = "Doodle Pad",
	category = "Simple",
	icon = "pencil",
	description = "A pad over the app to draw a window on: its boxes, circles, lines and labels go to the chat's agent, which builds it, or changes the window drawn over. Draws nothing until it hears `open`.",
	when = "Simple's shell only: it sends its chat the prompt.",
	props = {
		["seat"] = "the user's own chat's place in the shell's list: the prompt goes to `shell/agent-chat#talk-<seat>`; without it nothing is built",
		["mod"] = "the chat's window, once written: the pad shows it, to draw over",
		["launcher"] = "the app's window is only as high as the field: the pad grows it, and gives the room back if nothing is built",
	},
	styles = {
		-- The overlay brings the padding and the background.
		[".doodle-pad"] = { gap = 12 },
		[".doodle-canvas"] = { background = "card", border = "all", border_color = "border", radius = 10, clip = true },
		[".doodle-under"] = { opacity = 0.45 },
		[".doodle-label"] = { size = "small", weight = "semibold", padding = { 0, 4 } },
	},
	example = { id = "example", seat = 1 },

	init = function(previous: State?, _: any, restored: boolean?): State
		local state: State = previous or { open = false, shapes = {}, undo = {} } :: State
		-- The window may have changed since: it is asked again as the pad opens.
		state.live, state.sketch = nil, nil
		-- A relaunch opens the app as it was, but not with the pad over it.
		state.open = state.open and not restored
		return state
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local kind = if type(msg) == "table" then msg.msg else msg
		if kind == "open" then
			if state.open then
				return nil, nil
			end
			state.open = true
			-- Another chat's drawing, or its window, is not this one's.
			local here = `{props.seat or ""}:{props.mod or ""}`
			if state.drawn_for ~= here then
				state.shapes, state.undo, state.selected, state.labelling = {}, {}, nil, nil
				state.drawn_for = here
			end
			state.sketch = nil
			local sends: { any } = {}
			if props.launcher then
				state.grew = true
				table.insert(sends, { to = "app:grow", msg = { width = PAD + 220, height = 720 } })
			end
			if props.mod then
				table.insert(sends, { to = "app:window-state", msg = { mod = props.mod, id = "shown", sketch = true, reply = { under = props.mod } } })
			end
			return state, sends
		elseif kind == "close" then
			state.open, state.live = false, nil
			if state.grew then
				state.grew = nil
				return state, { { to = "app:grow", msg = "back" } }
			end
		elseif type(msg) == "table" and msg.under then
			state.sketch = if msg.under == props.mod then msg.sketch else nil
		elseif type(msg) == "table" and msg.ink then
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
		elseif kind == "build" and #state.shapes > 0 and props.seat then
			local sketch = state.sketch
			local width = if sketch then sketch.width else WINDOW.width
			local height = if sketch then sketch.height else WINDOW.height
			local prompt = describe(state.shapes, width, height, sketch ~= nil)
			state.open, state.shapes, state.undo, state.selected, state.grew = false, {}, {}, nil, nil
			-- By its full name: a component's `agent-chat#…` would look among
			-- what it drew itself.
			return state, { { to = `shell/agent-chat#talk-{props.seat}`, msg = { suggest = prompt } } }
		end
		if kind ~= "label" then
			state.labelling = nil
		end
		return state, nil
	end,

	build = function(props: Props, kept: State?)
		local state: State = kept or { open = false, shapes = {}, undo = {} } :: State
		if not state.open then
			return ui.row {}
		end
		local sketch = state.sketch
		local aspect = if sketch then sketch.height / sketch.width else WINDOW.height / WINDOW.width
		local w, h = PAD, math.floor(math.clamp(PAD * aspect, 320, 560))
		local paths, marks = inked(state, w, h)
		local selected = state.selected and state.shapes[state.selected]
		local changing = sketch ~= nil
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
			else ui.row { grow = true, ui.text { if changing then "Draw over the part to change, and label it." else "Draw the window. Click a shape to label it.", tone = "muted", size = "small" } }
		local pad = ui.column {
			class = "doodle-pad",
			ui.row {
				align = "center",
				ui.row { grow = true, ui.text { if changing then "Change it by drawing" else "Draw a window", weight = "semibold" } },
				icon_button { icon = "undo-2", size = "small", tooltip = "Undo (⌘Z)", disabled = #state.undo == 0, msg = "undo" },
				icon_button { icon = "trash-2", size = "small", tooltip = "Delete the shape", disabled = selected == nil, msg = "delete" },
				icon_button { icon = "x", size = "small", tooltip = "Close (Esc)", msg = "close" },
			},
			ui.column {
				class = "doodle-canvas",
				width = w,
				height = h,
				shrink = false,
				sketch and ui.row { class = "doodle-under", float = "fill", ui_sketch { sketch = sketch, width = w, height = h } },
				ui.row { float = "fill", ui.paths { width = w, height = h, paths = paths } },
				ui.column { float = "fill", pointer = { ink = true }, cursor = "crosshair", table.unpack(marks) },
			},
			ui.row {
				align = "center",
				gap = "small",
				hint,
				ui.button { "Clear", small = true, variant = "ghost", disabled = #state.shapes == 0, msg = "clear" },
				ui.button { if changing then "Change it" else "Build it", small = true, variant = "primary", disabled = #state.shapes == 0 or props.seat == nil, tooltip = if props.seat then nil else "Only a chat of your own builds", msg = "build" },
			},
		}
		return ui.row {
			ui.overlay {
				open = true,
				dismiss = "close",
				place = "center",
				backdrop = true,
				-- The overlay's padding, and its border, on each side.
				width = w + 34,
				keys = { escape = "close", ["secondary-z"] = "undo" },
				content = pad,
			},
		}
	end,
}
