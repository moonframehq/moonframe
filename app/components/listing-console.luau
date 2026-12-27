-- `listing` in its console look: as much as fits, one monospace line a
-- row, moved through by keys. The searches, the years, the list and the
-- open row are stacked; `f` puts the years, senders and more at the left.

local empty_state = use "empty-state"
local listing_data = use "listing-data"
local console_lines = use "console-lines"
local year_bars = use "year-bars"
local found: any = listing_data {}
local lines: any = console_lines {}
local mono = lines.mono

type Props = { held: any, state: any, rows: { any }, open: any, width: number, words: any, name: string?, refresh: boolean? }

-- How many searches show at once, and how wide the filters are.
local SEARCHES = 5
local SIDE = 180

local function searches(props: Props): { any }
	local list: { any } = props.held.about.searches or {}
	local drawn: { any } = {}
	for index = math.max(1, #list - SEARCHES + 1), #list do
		local on = props.state.query == index
		table.insert(drawn, (lines.query(list[index], on, { query = index })))
	end
	return drawn
end

local function filters(props: Props): any
	local held, state = props.held, props.state
	local about = held.about
	local counts = found.by_year(held, state)
	local most = 1
	for _, count in counts do
		most = math.max(most, count)
	end
	local drawn: { any } = { (lines.rule(mono("YEAR", "muted"))) }
	for year = about.last or 0, about.first or 1, -1 do
		table.insert(drawn, (lines.tally(tostring(year), counts[year] or 0, most, state.year == year, { year = year })))
	end
	table.insert(drawn, (lines.rule(mono("FROM", "muted"))))
	local senders = found.by_sender(held, state, 12)
	for _, sender in senders do
		table.insert(drawn, (lines.tally(sender.name, sender.count, senders[1].count, state.from == sender.name, { from = sender.name })))
	end
	table.insert(drawn, (lines.rule(mono("HAS", "muted"))))
	for _, has in { "file", "reply" } do
		local with = table.clone(state)
		with.has = has
		local count = 0
		for _, sender in found.by_sender(held, with, 10_000) do
			count += if state.from == nil or state.from == sender.name then sender.count else 0
		end
		table.insert(drawn, (lines.tally(has, count, #held.rows, state.has == has, { has = has })))
	end
	return ui.column { width = SIDE, shrink = false, gap = "none", scroll = true, style = { border = "right", border_color = "border" }, table.unpack(drawn) }
end

local function field(name: string, value: string): any
	return ui.row { height = 17, shrink = false, style = { gap = 8, padding = { 0, 8 } }, lines.cell(38, name, "muted"), mono(value) }
end

local function reader(props: Props): any
	local open = props.open
	local at = 0
	for index, row in props.rows do
		at = if row.id == open.id then index else at
	end
	local files: { any } = {}
	for index, file in open.files or {} do
		local told = props.held.files[`{open.id}:{index}`]
		table.insert(files, ui.row {
			shrink = false,
			height = 20,
			align = "center",
			style = { gap = 12, padding = { 0, 8 } },
			mono(`@ {file.name}  {file.size}`, nil, "bold"),
			file.opens and ui.row { hug = true, shrink = false, msg = { show = index }, mono(if index == 1 then "o open" else "open", "accent") },
			file.saves ~= false and ui.row { hug = true, shrink = false, msg = { save = index }, mono(if index == 1 then "s save" else "save", "accent") },
			told and mono(told.error or (if told.opened then "opened" else `saved: {told.name}`), if told.error then "danger" else "success"),
		})
	end
	return ui.column {
		grow = true,
		gap = "none",
		lines.rule(mono(`{at}/{#props.rows}`, "muted"), mono(open.subject or "", nil, "bold"), ui.spacer(), ui.row { hug = true, shrink = false, msg = "close", mono("esc close", "muted") }),
		if open.error
			then ui.row { style = { padding = { 6, 8 } }, mono(open.error, "danger") }
			elseif open.text == nil then ui.row { style = { padding = { 6, 8 } }, mono("...", "muted") }
			else ui.column {
				grow = true,
				gap = "none",
				open.from and field("From", open.from),
				open.to and field("To", if open.cc and open.cc ~= "" then `{open.to}, cc {open.cc}` else open.to),
				open.date and field("Date", open.date),
				-- A few at a time, so that the text keeps its room.
				#files > 0 and ui.column { height = math.min(#files, 4) * 20, shrink = false, gap = "none", scroll = #files > 4, table.unpack(files) },
				ui.column {
					key = `body-{open.id}`,
					grow = true,
					scroll = true,
					style = { padding = { 6, 8 } },
					ui.text { open.text, size = lines.SIZE, wrap = true, style = { font = "mono" } },
					open.cut and mono("(the rest is left out)", "muted"),
				},
			},
	}
end

return component {
	title = "Listing Console",
	category = "Lists",
	icon = "square-terminal",
	description = "The console look of a `listing`: a dense monospace line a row, moved through by keys.",
	when = "Inside `listing` only, which switches to it.",
	props = {
		["held"] = "what `listing-data` holds",
		["state"] = "the listing's own state",
		["rows"] = "the rows that pass its filters",
		["open"] = "the row open",
		["width"] = "the pixels it has",
		["words"] = "what rows are called, as `listing` takes it",
		["name"] = "what the list is of",
		["refresh"] = "it can be refreshed",
	},
	example = {
		held = { about = { searches = {}, first = 2024, last = 2026 }, rows = {}, by_id = {}, hits = {}, open = {}, files = {}, last = {}, heard = 0 },
		state = {},
		rows = {},
		width = 600,
	},

	build = function(props: Props)
		local held, state, rows = props.held, props.state, props.rows
		local about = held.about
		local words = props.words or {}
		local now = found.running(held)
		local label, detail = found.progress(held, props.words)
		local side = state.side == true and props.width >= 560
		local width = props.width - (if side then SIDE else 0)
		local look = { narrow = width < 520, wide = width >= 720, size = width >= 420, pick = about.pick, selected = state.selected, who = words.who, what = words.what }
		-- The row number told with it may be of the other look, in its order.
		local told: any, at = state.reveal, nil
		for index, row in rows do
			at = if row.id == state.selected then index else at
		end
		local scroll: any = if at and told then { row = at, seq = told.seq } else nil
		local asked: { any } = about.searches or {}
		local several = #asked > 1
		local filtered = #rows ~= #held.rows
		local head = lines.strip(
			mono(words.title or string.upper(props.name or "list"), nil, "bold"),
			#asked > 0 and mono(if several then found.count(#asked, "query", "queries") else asked[1].text),
			ui.spacer(),
			filtered and mono(`{#rows} of`, nil, "bold"),
			mono(if detail == "" then label else `{label}, {detail}`, nil, "bold")
		)
		local list: any = if #rows == 0
			then ui.column {
				grow = true,
				align = "center",
				justify = "center",
				empty_state(found.nothing(held, props.refresh, props.words)),
			}
			else ui.list {
				id = "console",
				count = #rows,
				row_height = lines.HIGH,
				grow = true,
				scroll_to = scroll,
				row = function(index)
					local row = rows[index]
					return row and lines.message(row, look, index, { open = row.id })
				end,
			}
		local middle = ui.column {
			grow = true,
			gap = "none",
			lines.columns(look),
			-- The divider over the open row drags to size it.
			ui.column {
				grow = true,
				gap = "none",
				ui.vsplit {
					id = "console-split",
					resize = "sized",
					ui.pane { padding = "none", gap = "none", list },
					ui.pane { padding = "none", gap = "none", size = state.tall or 236, reset = 236, min = 110, fixed = true, visible = props.open ~= nil, props.open and reader(props) },
				},
			},
			side and several and lines.rule(mono("QUERIES", "muted")),
			table.unpack(if side and several then searches(props) else {}),
		}
		local top: { any } = if several and not side then searches(props) else {}
		local hints: { any } = { { "j/k", "move" }, { "⏎", "open", "enter" }, { "/", "find", "slash" }, { "[ ]", "year" }, { "f", "filters", "side" } }
		local files: { any } = props.open and props.open.files or {}
		if files[1] and files[1].opens then
			table.insert(hints, { "o", "open file", "first-show" })
		end
		if files[1] and files[1].saves ~= false then
			table.insert(hints, { "s", "save file", "first-save" })
		end
		if props.refresh then
			table.insert(hints, { "r", "refresh", "refresh" })
		end
		table.insert(hints, if now then { "x", "stop", "stop" } else { "a", "all", "all" })
		table.insert(hints, { "c", "comfortable", "look" })
		return ui.column {
			grow = true,
			gap = "none",
			head,
			ui.column { shrink = false, gap = "none", table.unpack(top) },
			not side and about.first and (#held.rows > 0 or now ~= nil) and (about.last > about.first or #asked > 0) and ui.column {
				shrink = false,
				style = { padding = { 3, 8 } },
				year_bars { noun = words.one, first = about.first, last = about.last, counts = found.by_year(held, state), running = now ~= nil, reading = now and now.reading, picked = state.year, width = width - 16, cells = true },
			},
			state.finding and ui.row {
				height = 24,
				shrink = false,
				align = "center",
				style = { gap = 8, padding = { 0, 8 } },
				mono("/", "accent", "bold"),
				ui.input { id = "find", value = state.text or "", change = "find", submit = "found", keys = { escape = "close" }, focus = true, grow = true, style = { font = "mono", background = "#00000000", border = "none", shadow = "none", padding = 0 } },
			},
			ui.row { grow = true, gap = "none", align = "stretch", side and filters(props), middle },
			lines.keys(hints),
		}
	end,
}
