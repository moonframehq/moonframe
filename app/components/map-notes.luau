-- The notes on a `system-map`: a numbered pin on each card there is something
-- to say about, and its words on the map, tied to the card by a line, where
-- there is room for them. `map_notes {}` gives the function that draws them.
-- All of it is in the view's pixels: words are as large at any zoom.

export type Note = { id: string, text: string, title: string? }
-- A card as it is drawn, the box of its place, how far down its column goes,
-- and the side of its place it is at.
export type Card = { x: number, y: number, w: number, h: number, frame: Rect, bottom: number, right: boolean, title: string }
type Rect = { x: number, y: number, w: number, h: number }
type Spot = { box: Rect, line: { number } }
type Drawn = { lines: { any }, over: { any } }

local WIDE, PIN = 190, 22
-- Between a card and its words, from the edge, and between two notes.
local AWAY, EDGE, APART = 26, 8, 10
-- About how many characters go on a line, and how high one is.
local ACROSS, LINE = 27, 18

local function height(note: Note): number
	local lines = 1
	for _, part in string.split(note.text, "\n") do
		lines += math.max(1, math.ceil((utf8.len(part) or #part) / ACROSS))
	end
	return lines * LINE + 20
end

local function covers(a: Rect, b: Rect): number
	local w = math.min(a.x + a.w, b.x + b.w) - math.max(a.x, b.x)
	local h = math.min(a.y + a.h, b.y + b.h) - math.max(a.y, b.y)
	return if w > 0 and h > 0 then w * h else 0
end

-- Where a note may go: beside the place, level with its card, or over or
-- under the place, with a line that goes round it.
local function spots(card: Card, h: number, notes: { Rect }): { Spot }
	local out: { Spot } = {}
	local frame, middle = card.frame, card.y + math.min(card.h, 40) / 2
	for _, right in { card.right, not card.right } do
		local edge = if right then card.x + card.w else card.x
		local side = if right then frame.x + frame.w else frame.x
		local step = if right then 1 else -1
		local x = if right then side + AWAY else side - AWAY - WIDE
		table.insert(out, { box = { x = x, y = middle - h / 2, w = WIDE, h = h }, line = { edge, middle, side + step * AWAY, middle } })
		local rail = side + step * AWAY / 2
		local inner = if right then side - WIDE else side
		local ys = { frame.y + frame.h + AWAY, card.bottom + AWAY, frame.y - AWAY - h }
		for _, note in notes do
			table.insert(ys, note.y + note.h + APART)
		end
		for _, y in ys do
			local level = y + h / 2
			table.insert(out, { box = { x = inner, y = y, w = WIDE, h = h }, line = { edge, middle, rail, middle, rail, level, side, level } })
		end
	end
	return out
end

-- The spot that covers least, and of those the nearest.
local function best(card: Card, h: number, cards: { Rect }, frames: { Rect }, notes: { Rect }, width: number, tall: number): Spot
	local found: Spot?, least = nil, math.huge
	for _, spot in spots(card, h, notes) do
		local box = spot.box
		local seen = covers(box, { x = EDGE, y = EDGE, w = width - EDGE * 2, h = tall - EDGE * 2 })
		local cost = (box.w * box.h - seen) * 8 + math.abs(box.x - card.x) * 0.2 + math.abs(box.y - card.y)
		for _, note in notes do
			cost += covers(box, note) * 8
		end
		for _, other in cards do
			cost += covers(box, other) * 3
		end
		for _, frame in frames do
			cost += covers(box, frame)
		end
		if cost < least then
			found, least = spot, cost
		end
	end
	return found :: Spot
end

local function pin(n: number, card: Card, note: Note, msg: any): any
	return ui.row {
		class = "map-note-pin",
		float = { left = card.x + card.w - PIN / 2, top = card.y - PIN / 2 },
		width = PIN,
		height = PIN,
		align = "center",
		justify = "center",
		msg = msg,
		tooltip = msg and note.text,
		accessibility_label = `{n}. {note.title or card.title}: {note.text}`,
		ui.text { tostring(n), size = "small", weight = "semibold" },
	}
end

-- `card` gives a card by its id, or nil while it is out of sight. `shown` is
-- the note whose words are on the map, or true for all of them.
local function draw(notes: { Note }, card: (string) -> Card?, cards: { Rect }, frames: { Rect }, width: number, tall: number, shown: (number | boolean)?): Drawn
	local lines: { any }, over: { any }, placed: { Rect } = {}, {}, {}
	local pins: { any } = {}
	for n, note in notes do
		local at = card(note.id)
		if not at then
			continue
		end
		table.insert(pins, pin(n, at, note, if shown ~= true then { note = n } else nil))
		if shown ~= true and shown ~= n then
			continue
		end
		local h = height(note)
		local spot = best(at, h, cards, frames, placed, width, tall)
		table.insert(placed, spot.box)
		table.insert(lines, { points = spot.line, radius = 6, stroke = 1.5, color = "accent" })
		table.insert(over, ui.column {
			class = "map-note",
			float = { left = spot.box.x, top = spot.box.y },
			width = WIDE,
			gap = "none",
			ui.text { `{n}  {note.title or at.title}`, size = "small", weight = "semibold" },
			ui.text { note.text, size = "small" },
		})
	end
	-- A pin is never under another card's words.
	for _, each in pins do
		table.insert(over, each)
	end
	return { lines = lines, over = over }
end

return component {
	title = "Map Notes",
	category = "Data",
	icon = "message-square",
	description = "The function that puts numbered notes on the cards of a `system-map`; it draws nothing by itself.",
	when = "Inside `system-map` only, which takes `notes`.",
	props = {},
	styles = {
		[".map-note"] = { background = "card", border = "all", border_color = "accent/60", radius = 10, padding = { 8, 11 }, shadow = "0 6px 20px #00000026" },
		[".map-note-pin"] = { background = "accent", color = "accent-foreground", radius = 999 },
	},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Puts notes on a map's cards", tone = "muted" } else draw
	end,
}
