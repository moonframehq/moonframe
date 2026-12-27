-- One clip as a thin strip of its frames, with an end to drag on each side
-- and where it plays. It counts in the file's own seconds, and changes
-- nothing itself: a press or a drag is told to what draws it.

type Props = {
	width: number,
	-- The file's length, and the part of it that plays.
	length: number,
	from: number,
	to: number,
	at: number?,
	thumbs: any,
	change: any,
}

local HEIGHT = 26
-- An end's width: the frames start and stop that far from the edges.
local END = 9
local MOST = 48

return component {
	title = "Clip Strip",
	category = "Forms",
	icon = "scissors",
	description = "A thin strip of a video's frames with an end to drag on each side, to trim it, and a line where it plays.",
	when = "Trimming one video or sound. `clip-editor` draws it already. For a plain position use `slider`; for several clips in a row use `ui.tracks`.",
	props = {
		["width"] = "in pixels",
		["length"] = "the file's seconds",
		["from"] = "where the kept part starts, in the file's seconds",
		["to"] = "where it ends",
		["at"] = "where it plays, in the file's seconds; no line without it",
		["thumbs"] = "the file's `thumbs`, from `app.media.files[path]`; a plain strip without them",
		["change"] = "a table, sent as a press and a drag go on, with `value` (the file's seconds), `phase` (down, move, up) and, from an end, `edge`: \"from\" or \"to\"",
	},
	styles = {
		[".clip-strip"] = { background = "muted", radius = 6 },
		[".clip-strip-off"] = { background = "background/70" },
		[".clip-strip-end"] = { background = "accent", radius = 4 },
		[".clip-strip-grip"] = { background = "accent-foreground", radius = 1 },
		[".clip-strip-edge"] = { background = "accent" },
		-- White in a dark edge, seen on any picture in light and dark.
		[".clip-strip-line"] = { background = "#00000099" },
		[".clip-strip-line-core"] = { background = "#ffffff" },
	},
	example = { width = 480, length = 14, from = 2, to = 12, at = 6 },
	usage = [[local clip_strip = use "clip-strip"

clip_strip { width = 480, length = 14, from = state.from, to = state.to, at = state.at, change = { trim = true } }]],

	build = function(props: Props)
		local inner = math.max(1, props.width - 2 * END)
		local length = math.max(props.length, 0.001)
		local function x(at: number): number
			return END + math.clamp(at / length, 0, 1) * inner
		end
		local left, right = x(props.from), x(props.to)

		local frames: { any } = {}
		local thumbs = props.thumbs
		if thumbs and (thumbs.count or 0) > 0 and (thumbs.height or 0) > 0 then
			local count = math.clamp(math.ceil(inner / (HEIGHT * thumbs.width / thumbs.height)), 1, MOST)
			for index = 1, count do
				local at = (index - 0.5) / count * length
				local number = math.min(at // thumbs.every, thumbs.count - 1)
				frames[index] = ui.image { string.format(thumbs.pattern, number), width = inner / count, height = HEIGHT, fit = "cover" }
			end
		end

		-- Every piece is there always, empty when unused: a drag follows an end
		-- by its place among them, so none may come or go meanwhile.
		local function off(from: number, wide: number): Element
			return ui.row { class = "clip-strip-off", float = { left = from, top = 0 }, width = math.max(0, wide), height = HEIGHT }
		end
		local function grip(from: number, edge: string, value: number): Element
			local msg = table.clone(props.change or {})
			msg.edge = edge
			return ui.row {
				pointer = if props.change then msg else nil, range = if props.change then { min = 0, max = length, value = value, speed = length / inner } else nil,
				class = "clip-strip-end", float = { left = from, top = 0 }, width = END, height = HEIGHT, align = "center", justify = "center", cursor = "ew-resize",
				ui.row { class = "clip-strip-grip", width = 1.5, height = 10, shrink = false },
			}
		end
		return ui.row {
			width = props.width, height = HEIGHT, shrink = false, gap = "none",
			ui.row { class = "clip-strip", float = { left = END, top = 0 }, width = inner, height = HEIGHT, gap = "none", style = { clip = true }, pointer = props.change, range = if props.change then { min = 0, max = length } else nil, table.unpack(frames) },
			off(END, left - END), off(right, END + inner - right),
			-- The kept part, held between its ends.
			ui.row { class = "clip-strip-edge", float = { left = left, top = 0 }, width = math.max(0, right - left), height = 1.5 },
			ui.row { class = "clip-strip-edge", float = { left = left, top = HEIGHT - 1.5 }, width = math.max(0, right - left), height = 1.5 },
			ui.row {
				class = "clip-strip-line", float = { left = x(props.at or 0) - 2, top = 0 }, width = if props.at then 4 else 0, height = HEIGHT, justify = "center", style = { clip = true },
				ui.row { class = "clip-strip-line-core", width = 2, height = HEIGHT, shrink = false },
			},
			grip(left - END, "from", props.from), grip(right, "to", props.to),
		}
	end,
}
