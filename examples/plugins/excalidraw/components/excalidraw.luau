-- The Excalidraw editor, for a user and an agent (or any module) to draw in
-- together: sketches, freehand, pictures, the hand-drawn look.
--
-- The page (`web/`, built from `page/`) keeps the drawing with the host, as a
-- scene is soon past what a mod may hold.
-- `elements` says what the parent wants in it, and only what the parent
-- changed there since the last time is written, so the user's changes stay.
-- What comes back is an outline in words, handed to the view again so that
-- an agent's `look` reads it.
--
-- Where there is no `ui.web_view` (Linux, Windows) this draws them on a
-- `diagram-board`, where the user's changes are kept apart from these. It
-- joins shapes but draws no loose lines, so it says how many it leaves out.

local board = use "diagram-board"

type Item = { [string]: any }
type Props = {
	id: string,
	elements: { Item }?,
	remove: { string }?,
	show: any,
}
type State = { outline: string? }

local KINDS: { [string]: string } = { rectangle = "box", ellipse = "ellipse", diamond = "diamond", text = "text" }

-- The elements a `diagram-board` can draw (shapes, words, and arrows between
-- them), and how many others there are.
local function page(props: Props): (any, number)
	local shapes: { Item }, links: { Item } = {}, {}
	local left = 0
	for _, item in props.elements or {} do
		local kind = KINDS[item.type]
		if kind then
			local shape: Item = {
				id = item.id,
				kind = kind,
				x = item.x,
				y = item.y,
				w = item.width or 160,
				h = item.height or (if kind == "text" then 30 else 70),
				label = item.label or item.text,
				fill = if item.backgroundColor and string.match(item.backgroundColor, "^#%x+$") then item.backgroundColor else nil,
			}
			table.insert(shapes, shape)
		elseif item.from and item.to then
			local link: Item = { id = item.id, from = item.from, to = item.to, label = item.label, dashed = item.strokeStyle == "dashed" }
			table.insert(links, link)
		else
			left += 1
		end
	end
	return { id = "drawing", title = "Drawing", shapes = shapes, links = links, remove = props.remove }, left
end

return component {
	title = "Excalidraw",
	category = "Data",
	icon = "pencil",
	description = "The Excalidraw editor, for a user and an agent to draw in together: hand-drawn shapes, freehand, arrows, text and pictures, kept across launches, with Open and Export of .excalidraw, PNG and SVG files in its menu. The user's changes stay when the elements given are rewritten.",
	when = "A sketch, a whiteboard, a wireframe, anything freehand or with the hand-drawn look, or when they ask for Excalidraw. For a structured diagram (a flowchart, an architecture, several as tabs) use `diagram-board`, which is native and quicker.",
	props = {
		["id"] = "the drawing's id: letters, digits, - and _. The app keeps the drawing under it, so another id is another drawing",
		["elements"] = 'what to draw, a list, bottom first, of { id, type, x, y, width?, height?, label?, ... }. `type` is `rectangle`, `ellipse` or `diamond` (with a `label`), `text` (with `text`, `fontSize?`), `arrow` or `line` (with `from` and `to`, ids it joins, and a `label?`; or `x`, `y` and `points = { { 0, 0 }, { 80, 40 } }`). Any takes `strokeColor`, `backgroundColor` (#rrggbb), `fillStyle` (hachure, cross-hatch, solid), `strokeStyle` (solid, dashed, dotted), `strokeWidth`, `roughness` (0 to 2), `opacity` (0 to 100), `angle` (radians), and an arrow `startArrowhead` and `endArrowhead` (arrow, triangle, dot, bar). Keep ids: the user\'s changes go by them. Up to some 900',
		["remove"] = "ids of elements the user drew to take away",
		["show"] = "shows the whole drawing, once per new value",
	},
	example = {
		id = "example",
		elements = {
			{ id = "idea", type = "rectangle", x = 0, y = 0, width = 170, height = 80, label = "Idea", backgroundColor = "#a5d8ff" },
			{ id = "sketch", type = "ellipse", x = 320, y = 0, width = 170, height = 90, label = "Sketch", backgroundColor = "#b2f2bb", fillStyle = "solid" },
			{ id = "next", type = "arrow", from = "idea", to = "sketch", label = "draw it" },
		},
	},

	init = function(previous: State?): State
		return if type(previous) == "table" then previous else {}
	end,

	update = function(state: State, msg: any)
		local said = if type(msg) == "table" and type(msg.data) == "table" then msg.data else {}
		if type(said.outline) == "string" then
			state.outline = said.outline
		elseif type(said.link) == "string" and string.match(said.link, "^https?://") then
			return state, { { to = "app:open", msg = said.link } }
		end
		return state
	end,

	build = function(props: Props, state: State, app: any)
		if app and app.capabilities and app.capabilities["web-view"] then
			return ui.column {
				grow = true,
				gap = "none",
				ui.web_view {
					id = props.id,
					folder = "../web",
					data = { id = props.id, elements = props.elements, remove = props.remove, show = props.show },
					outline = state.outline,
				},
			}
		end
		local drawn, left = page(props)
		local canvas = board { id = `excalidraw-{props.id}`, pages = { drawn } }
		if left == 0 then
			return canvas
		end
		return ui.column {
			grow = true,
			gap = "small",
			ui.text { class = "muted", `Not shown: {left} loose {if left == 1 then "line" else "lines"}. Only the Excalidraw editor draws them, on macOS.` },
			canvas,
		}
	end,
}
