-- The Pieces tab: the bar of what is had, downloading and missing, and,
-- when the engine counts it piece by piece, the bar of how many connected
-- peers have each. The provider sends each bar as a few runs over 0 to 1
-- (crates/moonframe-torrent/src/details/rows.rs), so a torrent of 100,000
-- pieces draws as one element of a few hundred strokes at most.

local key_values = use "key-values"

type Run = { from: number, to: number, kind: string }

type Props = {
	pieces: any,
	-- Pixels: views cannot measure.
	width: number?,
}

-- Two strokes of 7 a bar: a path's stroke is at most 8 pixels.
local HEIGHT = 14
local STROKE = 7

local HAD = {
	have = { color = "accent", label = "Had" },
	partial = { color = "accent/45", label = "Partly had" },
	downloading = { color = "success", label = "Downloading" },
	missing = { color = "muted-foreground/20", label = "Missing" },
}

local SPREAD = {
	none = { color = "danger/70", label = "No peer" },
	one = { color = "warning", label = "One peer" },
	few = { color = "accent/55", label = "2 to 4" },
	many = { color = "accent", label = "5 or more" },
}

local function bar(runs: { Run }, colors: { [string]: any }, width: number): Element
	local paths: { any } = {}
	for _, run in runs do
		local look = colors[run.kind]
		local color = if look then look.color else "muted-foreground/20"
		for y = STROKE / 2, HEIGHT, STROKE do
			table.insert(paths, { points = { run.from * width, y, run.to * width, y }, color = color, stroke = STROKE })
		end
	end
	return ui.column {
		class = "riptide-pieces-bar",
		style = { width = width, height = HEIGHT },
		ui.paths { width = width, height = HEIGHT, paths = paths },
	}
end

local function legend(colors: { [string]: any }, order: { string }): Element
	local items: { any } = {}
	for _, kind in order do
		local look = colors[kind]
		table.insert(items, ui.row {
			align = "center", gap = "small",
			ui.row { class = "riptide-pieces-swatch", style = { background = look.color } },
			ui.text { look.label, size = "small", tone = "muted" },
		})
	end
	return ui.row { class = "riptide-pieces-legend", align = "center", table.unpack(items) }
end

return component {
	title = "Riptide Pieces",
	category = "Riptide",
	icon = "grid-3x3",
	description = "A torrent's pieces bar (had, downloading, missing) and availability bar, drawn from run-length runs.",
	styles = {
		[".riptide-pieces"] = { gap = 10, padding = { 12, 14 } },
		[".riptide-pieces-bar"] = { radius = 3, background = "muted-foreground/10" },
		[".riptide-pieces-title"] = { size = "small", weight = "medium" },
		[".riptide-pieces-legend"] = { gap = 12 },
		[".riptide-pieces-availability"] = { gap = 10, padding = { 8, 0, 0, 0 } },
		[".riptide-pieces-swatch"] = { width = 10, height = 10, radius = 2 },
	},
	example = {
		width = 480,
		pieces = {
			pieces = 1200, have = 700, downloading = 12, missing = 488, piece_size = "4.0 MiB", copies = "2.413",
			bar = {
				{ from = 0, to = 0.4, kind = "have" },
				{ from = 0.4, to = 0.42, kind = "downloading" },
				{ from = 0.42, to = 0.6, kind = "missing" },
				{ from = 0.6, to = 0.7, kind = "partial" },
				{ from = 0.7, to = 1, kind = "have" },
			},
			availability = {
				{ from = 0, to = 0.3, kind = "many" },
				{ from = 0.3, to = 0.5, kind = "few" },
				{ from = 0.5, to = 0.55, kind = "one" },
				{ from = 0.55, to = 0.6, kind = "none" },
				{ from = 0.6, to = 1, kind = "many" },
			},
		},
	},

	build = function(props: Props)
		local pieces = props.pieces
		local width = props.width or 640
		if pieces.pieces == 0 then
			return ui.column {
				class = "riptide-pieces",
				ui.text { "No pieces yet: the metadata is still coming", tone = "muted" },
			}
		end
		local rows: { any } = {
			{ "Pieces", if pieces.piece_size ~= "" then `{pieces.pieces} × {pieces.piece_size}` else tostring(pieces.pieces) },
			{ "Had", `{pieces.have} · downloading {pieces.downloading} · missing {pieces.missing}` },
		}
		if pieces.copies ~= "" then
			table.insert(rows, { "Availability", `{pieces.copies} copies among connected peers` })
		end
		return ui.column {
			class = "riptide-pieces",
			scroll = true,
			grow = true,
			ui.text { "Pieces", class = "riptide-pieces-title" },
			bar(pieces.bar, HAD, width),
			legend(HAD, { "have", "partial", "downloading", "missing" }),
			pieces.availability and ui.column {
				class = "riptide-pieces-availability",
				ui.text { "Availability", class = "riptide-pieces-title" },
				bar(pieces.availability, SPREAD, width),
				legend(SPREAD, { "many", "few", "one", "none" }),
			} or nil,
			key_values { width = 120, rows = rows },
		}
	end,
}
