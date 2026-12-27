-- `listing` in its comfortable look: its years over an inbox of threads, a
-- header a day, and the open message beside them.

local empty_state = use "empty-state"
local icon_button = use "icon-button"
local avatar = use "avatar"
local listing_data = use "listing-data"
local listing_threads = use "listing-threads"
local pill = use "pill"
local year_bars = use "year-bars"
local message_header = use "message-header"
local progress = use "progress"
local found: any = listing_data {}
local threads: any = listing_threads {}

type Props = { held: any, state: any, rows: { any }, open: any, width: number, words: any, name: string?, refresh: boolean? }

-- How many searches show before the rest fold, and how high a thread, one of
-- its older messages and a day's header are.
local SEARCHES = 3
local ROW = 56
local OLDER = 36
local DAY = 30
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
	-- What stands where the rows would be says it, once.
	local bare = #held.rows == 0 and not now
	if bare then
		label, detail = "", ""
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
			not bare and icon_button { icon = "search", size = "small", tooltip = "Find in these (/)", msg = "slash" },
			icon_button { icon = "square-terminal", size = "small", tooltip = "Console view (C)", msg = "look" },
		},
		#searches > 0 and ui.column {
			gap = "none",
			shrink = false,
			first > 1 and ui.row { hug = true, msg = "every", style = { padding = { 4, 10 } }, small(`{first - 1} more before`) },
			table.unpack(searches),
		},
		-- One year is one bar, which says nothing the count does not.
		about.first and not bare and (about.last > about.first or now ~= nil) and year_bars { noun = props.words and props.words.one, first = about.first, last = about.last, counts = found.by_year(held, state), running = now ~= nil, reading = now and now.reading, picked = state.year, width = props.width - 32 },
		state.finding and ui.input { id = "find", value = state.text or "", placeholder = "Find in these", change = "find", submit = "found", keys = { escape = "close" }, focus = true },
	}
end

-- What the list draws: a header a day, a thread's newest message, and under
-- the thread with the selected one, its older messages.
local function items(grouped: any, selected: any): ({ any }, number?)
	local drawn: { any } = {}
	local at: number? = nil
	local day: string? = nil
	for _, thread in grouped.list do
		local first = thread.rows[1]
		if first.day and first.day ~= day then
			day = first.day
			table.insert(drawn, { day = day })
		end
		local unfolded = false
		for _, row in thread.rows do
			unfolded = unfolded or row.id == selected
		end
		for index, row in thread.rows do
			if index > 1 and not unfolded then
				break
			end
			table.insert(drawn, { row = row, thread = thread, older = index > 1 })
			at = if row.id == selected then #drawn else at
		end
	end
	return drawn, at
end

local function height(item: any): number
	return if item.day then DAY elseif item.older then OLDER else ROW
end

local function day_header(index: number, day: string, messages: number, words: any): any
	return ui.row {
		key = `day-{index}`,
		class = "listing-comfortable-day",
		height = DAY,
		shrink = false,
		align = "center",
		gap = "small",
		ui.text { day, size = "small", weight = "semibold" },
		small(found.counted(messages, words)),
	}
end

-- A thread's row, under its newest message's subject; with `hidden`, it also
-- speaks for those folded under it.
local function thread_row(item: any, state: any, pick: any): any
	local row, thread = item.row, item.thread
	local folded = true
	for index, other in thread.rows do
		folded = folded and (index == 1 or other.id ~= state.selected)
	end
	local unread, files, best = row.unread == true, row.files == true, row.id == pick
	local starred = row.starred == true
	if folded then
		for _, other in thread.rows do
			unread = unread or other.unread == true
			files = files or other.files == true
			starred = starred or other.starred == true
			best = best or other.id == pick
		end
	end
	local read = threads.said(row.subject or "")
	local meta: { string } = { row.from or "" }
	if read.project then
		table.insert(meta, if read.number then `{read.project} {read.number}` else read.project)
	end
	if read.state then
		table.insert(meta, read.state)
	end
	local preview = if row.text and row.text ~= "" then ` — {row.text}` else ""
	return ui.row {
		key = `m{row.id}`,
		class = "listing-comfortable-row",
		height = ROW,
		shrink = false,
		align = "center",
		gap = "normal",
		selected = row.id == state.selected,
		msg = { open = row.id },
		avatar { name = row.from or "", letters = 1, shape = "circle", size = "large" },
		ui.column {
			grow = true,
			gap = "none",
			ui.row {
				gap = "small",
				align = "center",
				unread and ui.row { class = "listing-comfortable-unread", width = 7, height = 7, shrink = false },
				best and ui.row { hug = true, shrink = false, pill { label = "Best match", icon = "sparkles", tone = "accent" } },
				ui.text { read.title, weight = if unread then "bold" else "medium", truncate = true },
				#thread.rows > 1 and ui.row { hug = true, shrink = false, ui.badge(tostring(#thread.rows)) },
			},
			small(table.concat(meta, " · ") .. preview),
		},
		starred and ui.icon { name = "star", size = "small", tone = "warning" },
		files and ui.icon { name = "paperclip", size = "small", tone = "muted" },
		row.time and ui.row { hug = true, shrink = false, small(row.time) },
	}
end

local function older_row(item: any, state: any, pick: any): any
	local row, first = item.row, item.thread.rows[1]
	local when = if row.day == first.day then row.time else row.day
		return ui.row {
		key = `m{row.id}`,
		class = { "listing-comfortable-row", "listing-comfortable-older" },
		height = OLDER,
		shrink = false,
		align = "center",
		gap = "small",
		selected = row.id == state.selected,
		msg = { open = row.id },
		ui.icon { name = "corner-down-right", size = "small", tone = "muted" },
		ui.row { hug = true, shrink = false, ui.text { row.from or "", size = "small", weight = if row.unread then "bold" else "medium" } },
		ui.row { grow = true, small(row.text or "") },
		row.id == pick and ui.icon { name = "sparkles", size = "small", tone = "accent" },
		row.starred and ui.icon { name = "star", size = "small", tone = "warning" },
		row.files and ui.icon { name = "paperclip", size = "small", tone = "muted" },
		when and ui.row { hug = true, shrink = false, small(when) },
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
	description = "The comfortable look of a `listing`: a bar a year where there are several, an inbox of threads under their days, and the open message.",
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
		[".listing-comfortable-day"] = { padding = { 0, 16 }, background = "secondary" },
		[".listing-comfortable-row"] = { padding = { 0, 16 }, border = "bottom", border_color = "border" },
		[".listing-comfortable-row:hover"] = { background = "list-hover" },
		[".listing-comfortable-row:selected"] = { background = "accent/10" },
		[".listing-comfortable-older"] = { padding = { 0, 16, 0, 60 } },
		[".listing-comfortable-unread"] = { background = "accent", radius = 999 },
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
		local grouped = threads.of(props.held, rows)
		local drawn, at = items(grouped, state.selected)
		-- The listing says which message to show; here it has another place.
		local told: any = state.reveal
		local scroll: any = if at and told then { row = at, seq = told.seq } else nil
		local list: any = ui.list {
			id = "inbox",
			count = #drawn,
			row_height = function(index)
				return height(drawn[index])
			end,
			grow = true,
			scroll_to = scroll,
			row = function(index)
				local item = drawn[index]
				if not item then
					return nil
				elseif item.day then
					return day_header(index, item.day, grouped.days[item.day], props.words)
				end
				return if item.older then older_row(item, state, pick) else thread_row(item, state, pick)
			end,
		}
		if #rows == 0 then
			list = ui.column {
				grow = true,
				align = "center",
				justify = "center",
				empty_state(found.nothing(props.held, props.refresh, props.words)),
			}
		end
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
