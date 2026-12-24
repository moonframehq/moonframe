-- `mail-window` in its console look: as much as fits, one monospace line a
-- message, moved through by keys. The searches, the years, the list and the
-- open message are stacked; `f` puts the years, senders and more at the left.

local mail_found = use "mail-found"
local mail_lines = use "mail-lines"
local mail_years = use "mail-years"
local found: any = mail_found {}
local lines: any = mail_lines {}
local mono = lines.mono

type Props = { held: any, state: any, rows: { any }, open: any, width: number }

-- How many searches show at once, and how wide the filters are.
local SEARCHES = 5
local SIDE = 180

local function searches(props: Props): { any }
	local list: { any } = props.held.mail.searches or {}
	local drawn: { any } = {}
	for index = math.max(1, #list - SEARCHES + 1), #list do
		local on = props.state.query == index
		table.insert(drawn, (lines.query(list[index], on, { query = index })))
	end
	return drawn
end

local function filters(props: Props): any
	local held, state = props.held, props.state
	local mail = held.mail
	local counts = found.by_year(held, state)
	local most = 1
	for _, count in counts do
		most = math.max(most, count)
	end
	local drawn: { any } = { (lines.rule(mono("YEAR", "muted"))) }
	for year = mail.last or 0, mail.first or 1, -1 do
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
	local open, state = props.open, props.state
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
			ui.row { hug = true, shrink = false, msg = { save = index }, mono(if index == 1 then "s save" else "save", "accent") },
			told and mono(told.error or (if told.opened then "opened" else `saved: {told.name}`), if told.error then "danger" else "success"),
		})
	end
	return ui.column {
		height = math.max(state.tall or 0, 236),
		shrink = false,
		gap = "none",
		lines.rule(mono(`{at}/{#props.rows}`, "muted"), mono(open.subject or "", nil, "bold"), ui.spacer(), ui.row { hug = true, shrink = false, msg = "close", mono("esc close", "muted") }),
		if open.error
			then ui.row { style = { padding = { 6, 8 } }, mono(open.error, "danger") }
			elseif open.text == nil then ui.row { style = { padding = { 6, 8 } }, mono("...", "muted") }
			else ui.column {
				grow = true,
				gap = "none",
				field("From", open.from),
				field("To", if open.cc and open.cc ~= "" then `{open.to}, cc {open.cc}` else open.to),
				field("Date", open.date or ""),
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
	title = "Mail Console",
	category = "Simple",
	icon = "square-terminal",
	description = "What a chat's msgvault searches found, in a dense monospace look moved through by keys.",
	when = "Inside `mail-window` only, which switches to it.",
	props = {
		["held"] = "what `mail-found` holds",
		["state"] = "the window's own state",
		["rows"] = "the messages that pass its filters",
		["open"] = "the message open",
		["width"] = "the pixels it has",
	},
	example = {
		held = { mail = { searches = {}, first = 2024, last = 2026 }, rows = {}, by_id = {}, hits = {}, open = {}, files = {}, last = {}, heard = 0 },
		state = {},
		rows = {},
		width = 600,
	},

	build = function(props: Props)
		local held, state, rows = props.held, props.state, props.rows
		local mail = held.mail
		local now = found.running(held)
		local label, detail = found.progress(held)
		local side = state.side == true and props.width >= 560
		local width = props.width - (if side then SIDE else 0)
		local look = { narrow = width < 520, size = width >= 420, pick = mail.pick, selected = state.selected }
		local list: { any } = mail.searches or {}
		local several = #list > 1
		local filtered = #rows ~= #held.rows
		local head = lines.strip(
			mono("MSGVAULT", nil, "bold"),
			mono(if several or #list == 0 then found.count(#list, "query", "queries") else list[1].text),
			ui.spacer(),
			filtered and mono(`{#rows} of`, nil, "bold"),
			mono(`{label}, {detail}`, nil, "bold")
		)
		local middle = ui.column {
			grow = true,
			gap = "none",
			lines.columns(look),
			ui.list {
				id = "console",
				count = #rows,
				row_height = lines.HIGH,
				grow = true,
				scroll_to = state.reveal,
				row = function(index)
					local row = rows[index]
					return row and lines.message(row, look, index, { open = row.id })
				end,
			},
			props.open and reader(props),
			side and several and lines.rule(mono("QUERIES", "muted")),
			table.unpack(if side and several then searches(props) else {}),
		}
		local top: { any } = if several and not side then searches(props) else {}
		return ui.column {
			grow = true,
			gap = "none",
			head,
			ui.column { shrink = false, gap = "none", table.unpack(top) },
			not side and mail.first and ui.column {
				shrink = false,
				style = { padding = { 3, 8 } },
				mail_years { first = mail.first, last = mail.last, counts = found.by_year(held, state), running = now ~= nil, reading = now and now.reading, picked = state.year, width = width - 16, cells = true },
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
			lines.keys {
				{ "j/k", "move" },
				{ "⏎", "open", "enter" },
				{ "/", "find", "slash" },
				{ "[ ]", "year" },
				{ "f", "filters", "side" },
				{ "o", "open file", "first-show" },
				{ "s", "save file", "first-save" },
				if now then { "x", "stop", "stop" } else { "a", "all", "all" },
				{ "c", "comfortable", "look" },
			},
		}
	end,
}
