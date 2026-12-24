-- A list's years, a piece each: how much of it a search has read, and what it
-- found where. As bars, or with `cells` as one line of cells, darker where
-- there is more. It fits the width it is given, however many years there are.

type Props = {
	first: number,
	last: number,
	counts: { [number]: number },
	-- The year being read: those before it are not yet.
	reading: number?,
	running: boolean?,
	picked: number?,
	width: number,
	cells: boolean?,
	noun: string?,
	to: string?,
}

-- The tallest bar.
local TALL = 34

local function bar(props: Props, year: number, wide: number, most: number, every: number): any
	local hits = props.counts[year] or 0
	local now = props.running and year == props.reading
	local read = not props.running or (props.reading ~= nil and year > props.reading)
	local dim = props.picked ~= nil and props.picked ~= year
	local strong = now or props.picked == year
	return ui.column {
		key = tostring(year),
		width = wide,
		shrink = false,
		gap = "none",
		align = "center",
		msg = if hits > 0 then { year = year } else nil,
		to = props.to,
		tooltip = `{year}: {hits} {props.noun or "message"}{if hits == 1 then "" else "s"}`,
		class = "year-bars-bar",
		selected = props.picked == year,
		ui.column {
			height = TALL + 18,
			justify = "end",
			align = "center",
			gap = "none",
			shrink = false,
			hits > 0 and wide >= 18 and ui.text { tostring(hits), size = 10, tone = "muted" },
			hits > 0 and ui.row {
				width = math.min(24, wide - 4),
				height = 4 + math.floor((TALL - 4) * hits / most),
				shrink = false,
				style = { background = if dim then "accent/35" else "accent", radius = 3 },
			},
			now and hits == 0 and wide >= 14 and ui.icon { name = "loader-circle", size = "small", spin = true, tone = "accent" },
		},
		-- The progress itself: a piece a year.
		ui.row {
			height = 4,
			width = wide - 2,
			shrink = false,
			style = { margin = { 4, 0 }, radius = 2, background = if read then "accent" elseif now then "accent/45" else "muted-foreground/20" },
		},
		ui.row {
			height = 14,
			justify = "center",
			shrink = false,
			(props.last - year) % every == 0 and ui.text { string.format("’%02d", year % 100), size = 10, weight = if strong then "semibold" else "normal", tone = if strong then nil else "muted" },
		},
	}
end

local function cell(props: Props, year: number, wide: number): any
	local hits = props.counts[year] or 0
	local now = props.running and year == props.reading
	local read = not props.running or (props.reading ~= nil and year > props.reading)
	local shade: string? = nil
	if hits >= 6 then
		shade = "accent"
	elseif hits >= 3 then
		shade = "accent/40"
	elseif hits > 0 then
		shade = "accent/20"
	elseif read then
		shade = "accent/8"
	end
	local ink = if hits >= 6 then "accent-foreground" else nil
	local counted = wide >= 34
	return ui.row {
		key = tostring(year),
		width = wide,
		shrink = false,
		height = 20,
		align = "center",
		justify = "center",
		msg = if hits > 0 then { year = year } else nil,
		to = props.to,
		tooltip = `{year}: {hits} {props.noun or "message"}{if hits == 1 then "" else "s"}`,
		style = {
			gap = 3,
			background = shade :: any,
			color = ink :: any,
			border = if props.picked == year or now then "all" else nil,
			border_color = "accent",
		},
		wide >= 16 and ui.text { string.format("%02d", year % 100), size = 10, style = { font = "mono" }, tone = if ink then nil else "muted" },
		counted and ui.text { if now then "…" elseif not read and hits == 0 then "" elseif hits == 0 then "·" else tostring(hits), size = 10, weight = "bold", style = { font = "mono" } },
	}
end

return component {
	title = "Year Bars",
	category = "Lists",
	icon = "chart-column",
	description = "A list's years as bars or as one line of cells: which a search has read, which it reads, and what it found in each.",
	when = "Over a list that goes back years, or is searched a year at a time; `listing` has it built in. For other quantities use `bar-chart`.",
	props = {
		["first"] = "the oldest year",
		["last"] = "the newest",
		["counts"] = "how many there are, by year",
		["running"] = "a search is at work: those older than `reading` show as not read",
		["reading"] = "the year being read",
		["picked"] = "the one the list is filtered by",
		["width"] = "the pixels it has",
		["cells"] = "one line of cells instead of bars",
		["noun"] = "what is counted, in the tooltips (default \"message\")",
		["to"] = "mod to send `{ year }` to, if not the drawing one",
	},
	styles = {
		[".year-bars-bar"] = { radius = 6, padding = { 2, 0 } },
		[".year-bars-bar:hover"] = { background = "list-hover" },
		[".year-bars-bar:selected"] = { background = "accent/10" },
	},
	example = { first = 2012, last = 2026, counts = { [2026] = 2, [2024] = 3, [2022] = 4, [2021] = 11 }, running = true, reading = 2017, width = 480 },

	build = function(props: Props)
		local years = math.max(props.last - props.first + 1, 1)
		local most = 1
		for _, hits in props.counts do
			most = math.max(most, hits)
		end
		local gap = if props.cells then 1 else 0
		local wide = math.max(math.floor(props.width / years) - gap, 3)
		-- Two digits need about 18 pixels.
		local every = math.ceil(18 / wide)
		local drawn: { any } = {}
		for year = props.first, props.last do
			table.insert(drawn, if props.cells then cell(props, year, wide) else bar(props, year, wide, most, every))
		end
		return ui.row { shrink = false, style = { gap = gap }, table.unpack(drawn) }
	end,
}
