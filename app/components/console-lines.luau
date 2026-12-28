-- The pieces of the console look: one monospace line a row, inverse bars
-- and key hints. `console_lines {}` gives the functions.

local SIZE = 11.5
-- How high a line is.
local HIGH = 18

local function mono(text: string, tone: string?, weight: string?): any
	return ui.text { text, size = SIZE, tone = tone :: any, weight = weight :: any, truncate = true, style = { font = "mono" } }
end

local function cell(width: number, text: string, tone: string?, weight: string?, right: boolean?): any
	return ui.row { width = width, shrink = false, justify = if right then "end" else nil, mono(text, tone, weight) }
end

-- An inverse bar, as a phone's title bar was.
local function strip(...: any): any
	return ui.row { height = 22, shrink = false, align = "center", style = { gap = 8, padding = { 0, 8 }, background = "foreground", color = "background" }, ... }
end

local function rule(...: any): any
	return ui.row { height = HIGH, shrink = false, align = "center", style = { gap = 8, padding = { 0, 8 }, background = "secondary" }, ... }
end

type Look = { narrow: boolean?, wide: boolean?, size: boolean?, pick: any, selected: any, who: string?, what: string? }

-- How wide the sender's column is.
local function who(look: Look): number
	return if look.narrow then 84 elseif look.wide then 160 else 104
end

local function message(row: any, look: Look, index: number, msg: any): any
	local on = look.selected == row.id
	local pick = look.pick == row.id
	local quiet = if on then nil else "muted"
	return ui.row {
		key = `m{row.id}`,
		height = HIGH,
		shrink = false,
		align = "center",
		msg = msg,
		style = {
			gap = 8,
			padding = { 0, 8 },
			background = if on then "accent" elseif index % 2 == 0 then "muted-foreground/5" else nil,
			color = if on then "accent-foreground" else nil,
		},
		cell(8, if pick then "★" elseif row.unread then "•" else "", if on then nil else "accent", "bold"),
		cell(58, row.date or "", quiet),
		cell(who(look), row.from or "", nil, if pick then "bold" else "medium"),
		ui.row {
			grow = true,
			style = { gap = 8, clip = true },
			-- All of the subject shows where it fits; the text has what is left.
			ui.row { shrink = true, hug = true, mono(row.subject or "", nil, if pick then "bold" else nil) },
			not look.narrow and ui.row { grow = true, mono(row.text or "", quiet) },
		},
		cell(8, if row.files then "@" else "", quiet),
		look.size and cell(36, row.size or "", quiet, nil, true),
	}
end

local function columns(look: Look): any
	return rule(
		cell(8, ""),
		cell(58, "DATE", "muted"),
		cell(who(look), look.who or "FROM", "muted"),
		ui.row { grow = true, mono(if look.narrow or look.what then look.what or "SUBJECT" else "SUBJECT / TEXT", "muted") },
		cell(8, "@", "muted"),
		look.size and cell(36, "SIZE", "muted", nil, true)
	)
end

-- One search: what it asked, what it found and how long it took.
local function query(search: any, on: boolean, msg: any): any
	local running = search.state == "running"
	local mark = if running then ">" elseif search.state == "failed" then "!" elseif search.found == 0 then "-" else "+"
	local tail = if running then `{search.read}/{search.years}` elseif search.seconds then string.format("%.1fs", search.seconds) else ""
	return ui.row {
		height = 17,
		shrink = false,
		align = "center",
		msg = msg,
		tooltip = search.error,
		style = { gap = 8, padding = { 0, 8 }, background = if on then "accent/20" else nil },
		cell(8, mark, if running then "accent" elseif mark == "!" then "danger" else "muted", "bold"),
		ui.row { grow = true, mono(search.text, if mark == "-" then "muted" else nil) },
		cell(56, tostring(search.found) .. (if search.more then "+" else ""), nil, nil, true),
		cell(44, tail, "muted", nil, true),
	}
end

-- One line of a filter: its name, a bar and how many.
local function tally(name: string, hits: number, most: number, on: boolean, msg: any): any
	return ui.row {
		height = 17,
		shrink = false,
		align = "center",
		msg = hits > 0 and msg or nil,
		style = { gap = 6, padding = { 0, 8 }, background = if on then "accent" else nil, color = if on then "accent-foreground" else nil },
		cell(84, name, if on or hits > 0 then nil else "muted"),
		ui.row { grow = true, ui.row { width = math.floor(30 * hits / math.max(most, 1)), height = 7, shrink = false, style = { background = if on then "accent-foreground" else "accent/50" } } },
		cell(24, if hits == 0 then "·" else tostring(hits), if on then nil else "muted", nil, true),
	}
end

-- One key and what it does, clickable too.
local function keys(list: { any }): any
	local drawn: { any } = {}
	for _, key in list do
		table.insert(drawn, ui.row { hug = true, shrink = false, msg = key[3], style = { gap = 5 }, mono(key[1], nil, "bold"), mono(key[2], "muted") })
	end
	return ui.row { height = 22, shrink = false, align = "center", style = { gap = 14, clip = true, padding = { 0, 8 }, border = "top", border_color = "border" }, table.unpack(drawn) }
end

local all = { SIZE = SIZE, HIGH = HIGH, mono = mono, cell = cell, strip = strip, rule = rule, message = message, columns = columns, query = query, tally = tally, keys = keys }

return component {
	title = "Console Lines",
	category = "Lists",
	icon = "rows-4",
	description = "The functions that draw a dense console look: lines, bars and key hints in a monospace font.",
	when = "Inside `listing`, or for a dense view of your own that should look like its console.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then strip(mono("ORDERS", nil, "bold"), mono "37 found") else all
	end,
}
