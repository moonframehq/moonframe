-- `listing` in its comfortable look: its years over an inbox of rows, and the
-- open one beside them.

local icon_button = use "icon-button"
local listing_data = use "listing-data"
local mail_row = use "mail-row"
local year_bars = use "year-bars"
local message_header = use "message-header"
local progress = use "progress"
local found: any = listing_data {}

type Props = { held: any, state: any, rows: { any }, open: any, width: number, words: any, name: string?, refresh: boolean? }

-- How many searches show before the rest fold, and a row's height.
local SEARCHES = 3
local ROW = 98
-- Under this the open row takes the list's place.
local BESIDE = 700

local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end

local function search(entry: any, on: boolean, index: number, wide: boolean): any
	local running = entry.state == "running"
	local none = not running and entry.found == 0
	local result = if entry.state == "failed" then "failed"
		elseif running and entry.reading then `{entry.reading} · {entry.found} found`
		elseif none then "nothing"
		else `{entry.found}{if entry.more then "+" else ""} found`
	return ui.row {
		class = "listing-comfortable-search",
		key = `s{index}`,
		gap = "small",
		align = "center",
		shrink = false,
		height = 28,
		selected = on,
		msg = { query = index },
		tooltip = entry.error,
		if running then ui.icon { name = "loader-circle", size = "small", spin = true, tone = "accent" }
			elseif entry.state == "failed" then ui.icon { name = "circle-x", size = "small", tone = "danger" }
			elseif none then ui.icon { name = "minus", size = "small", tone = "muted" }
			else ui.icon { name = "check", size = "small", tone = "success" },
		ui.text { entry.text, size = "small", style = { font = "mono" }, truncate = true, tone = if none then "muted" else nil },
		ui.spacer(),
		running and wide and progress { value = entry.read / math.max(entry.years, 1), width = 140, percent = false },
		ui.row { width = 100, justify = "end", shrink = false, small(result) },
	}
end

local function head(props: Props): any
	local held, state = props.held, props.state
	local about = held.about
	local now = found.running(held)
	local label, detail = found.progress(held, props.words)
	local picked = #props.rows ~= #held.rows
	if picked and not now then
		label = found.counted(#props.rows, props.words) .. (if state.year then ` in {state.year}` else "")
		detail = `of {#held.rows}`
	end
	local list: { any } = about.searches or {}
	local first = if state.every then 1 else math.max(1, #list - SEARCHES + 1)
	local searches: { any } = {}
	if #list > 1 then
		for index = first, #list do
			table.insert(searches, search(list[index], state.query == index, index, props.width >= 560))
		end
	end
	return ui.column {
		class = "listing-comfortable-head",
		shrink = false,
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.text { label, weight = "semibold", truncate = true },
			small(detail),
			ui.spacer(),
			now and ui.button { "Stop", small = true, variant = "outline", msg = "stop" },
			picked and ui.button { "Show All", icon = "x", small = true, variant = "outline", msg = "all" },
			props.refresh and icon_button { icon = "refresh-cw", size = "small", tooltip = "Refresh (R)", msg = "refresh" },
			icon_button { icon = "search", size = "small", tooltip = "Find in these (/)", msg = "slash" },
			icon_button { icon = "square-terminal", size = "small", tooltip = "Console view (C)", msg = "look" },
		},
		#searches > 0 and ui.column {
			gap = "none",
			shrink = false,
			first > 1 and ui.row { hug = true, msg = "every", style = { padding = { 4, 10 } }, small(`{first - 1} more before`) },
			table.unpack(searches),
		},
		about.first and (about.last > about.first or #list > 0) and year_bars { noun = props.words and props.words.one, first = about.first, last = about.last, counts = found.by_year(held, state), running = now ~= nil, reading = now and now.reading, picked = state.year, width = props.width - 32 },
		state.finding and ui.input { id = "find", value = state.text or "", placeholder = "Find in these", change = "find", submit = "found", keys = { escape = "close" }, focus = true },
	}
end

local function reader(props: Props, beside: boolean): any
	local open = props.open
	local files: { any } = {}
	for index, file in open.files or {} do
		local told = props.held.files[`{open.id}:{index}`]
		local says = if told == nil then file.size elseif told.error then told.error elseif told.opened then "Opened" else `Saved in Downloads as {told.name}`
		table.insert(files, ui.row {
			class = "listing-comfortable-file",
			gap = "small",
			align = "center",
			shrink = false,
			ui.icon { name = "file-text", tone = "muted" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { file.name, weight = "medium", truncate = true },
				ui.text { says, size = "small", tone = if told and told.error then "danger" else "muted", truncate = true },
			},
			file.opens and ui.button { "Open", small = true, variant = "outline", msg = { show = index } },
			file.saves ~= false and ui.button { "Save", small = true, variant = "outline", msg = { save = index } },
		})
	end
	local body: any
	if open.error then
		body = ui.text { open.error, tone = "danger", wrap = true }
	elseif open.text == nil then
		body = ui.icon { name = "loader-circle", spin = true, tone = "muted" }
	else
		body = ui.column {
			gap = "normal",
			message_header { subject = open.subject or "", from = open.name or open.from or "", email = open.email, recipients = open.to, cc = if open.cc ~= "" then open.cc else nil, date = open.date },
			#files > 0 and ui.column { gap = "small", shrink = false, table.unpack(files) },
			ui.text { open.text, wrap = true },
			open.cut and small "The rest is left out.",
		}
	end
	return ui.column {
		class = if beside then { "listing-comfortable-reader", "listing-comfortable-beside" } else "listing-comfortable-reader",
		width = if beside then math.floor(props.width * 0.53) else nil,
		grow = not beside,
		shrink = not beside,
		gap = "none",
		ui.row {
			shrink = false,
			style = { padding = { 8, 10, 0, 10 } },
			not beside and ui.button { "Back", icon = "chevron-left", small = true, variant = "ghost", msg = "close" },
			ui.spacer(),
			beside and icon_button { icon = "x", size = "small", tooltip = "Close (Esc)", msg = "close" },
		},
		ui.column { key = `body-{open.id}`, grow = true, scroll = true, style = { padding = { 4, 18, 18, 18 } }, body },
	}
end

return component {
	title = "Listing Comfortable",
	category = "Lists",
	icon = "mail",
	description = "The comfortable look of a `listing`: a bar a year, an inbox of rows and the open one.",
	when = "Inside `listing` only, which switches to it.",
	props = {
		["held"] = "what `listing-data` holds",
		["state"] = "the listing's own state",
		["rows"] = "the rows that pass its filters",
		["open"] = "the row open",
		["width"] = "the pixels it has",
		["words"] = "what rows are called, as `listing` takes it",
		["name"] = "what the list is of",
		["refresh"] = "it has a refresh button",
	},
	styles = {
		[".listing-comfortable-head"] = { gap = 10, padding = { 12, 16, 10, 16 }, border = "bottom", border_color = "border" },
		[".listing-comfortable-search"] = { padding = { 0, 10 }, radius = 7 },
		[".listing-comfortable-search:hover"] = { background = "list-hover" },
		[".listing-comfortable-search:selected"] = { background = "accent/10" },
		[".listing-comfortable-beside"] = { border = "left", border_color = "border" },
		[".listing-comfortable-file"] = { border = "all", border_color = "border", radius = 10, padding = { 9, 12 } },
	},
	example = {
		held = { about = { searches = {}, first = 2024, last = 2026 }, rows = {}, by_id = {}, hits = {}, open = {}, files = {}, last = {}, heard = 0 },
		state = {},
		rows = {},
		width = 600,
	},

	build = function(props: Props)
		local state, rows = props.state, props.rows
		local pick = props.held.about.pick
		local beside = props.open ~= nil and props.width >= BESIDE
		local list = ui.list {
			id = "inbox",
			count = #rows,
			row_height = ROW,
			grow = true,
			scroll_to = state.reveal,
			row = function(index)
				local row = rows[index]
				return row and ui.column {
					key = `m{row.id}`,
					gap = "none",
					height = ROW,
					mail_row {
						from = row.from or "",
						subject = row.subject,
						unread = row.unread,
						starred = row.starred,
						preview = row.text,
						time = row.day,
						attachment = row.files,
						tag = if row.id == pick then { label = "Best match", icon = "sparkles", tone = "accent" } else nil,
						selected = row.id == state.selected,
						msg = { open = row.id },
					},
				}
			end,
		}
		return ui.column {
			grow = true,
			gap = "none",
			(props.open == nil or beside) and head(props),
			ui.row {
				grow = true,
				gap = "none",
				align = "stretch",
				(props.open == nil or beside) and ui.column { grow = true, gap = "none", list },
				props.open and reader(props, beside),
			},
		}
	end,
}
