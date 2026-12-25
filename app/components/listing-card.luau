-- The first of a list, with a button for all of it: how far a search is, a few
-- rows and the best match on top. It draws `items`, or follows a `source` (a
-- provider) as `listing` does; once the window of `board` shows the list, it
-- is one line.

local listing_data = use "listing-data"
local console_lines = use "console-lines"
local mail_row = use "mail-row"
local year_bars = use "year-bars"
local progress = use "progress"
local found: any = listing_data {}
local lines: any = console_lines {}
local mono = lines.mono

type Props = { id: string?, source: string?, board: string?, made: any, items: { any }?, searches: { any }?, pick: any, look: string?, full: boolean?, words: any }
type State = { key: string, width: number, heard: number, problem: string? }

-- How many messages it shows, in each look.
local ROWS, LINES = 4, 11

-- By the card's id and board; never in the state, which is saved to disk.
local boards: { [string]: any } = {}
local NONE: { any } = {}

local function held_by(key: string): any
	local held = boards[key] or found.new()
	boards[key] = held
	return held
end

local function tell(props: Props, msg: any): any
	msg.board = props.board
	return { to = props.source or "parent", msg = msg }
end

-- The first ones, with the agent's pick on top.
local function first(held: any, most: number): { any }
	local pick = held.by_id[held.about.pick or 0]
	local out: { any } = { pick }
	for _, row in held.rows do
		if #out >= most then
			break
		elseif row ~= pick then
			table.insert(out, row)
		end
	end
	return out
end

local function console(state: State, held: any, props: Props): any
	local about, words = held.about, props.words or {}
	local now = found.running(held)
	local label, detail = found.progress(held, props.words)
	local width = state.width - 2
	local look = { narrow = width < 520, pick = about.pick, selected = about.pick }
	local drawn: { any } = {}
	for index, row in first(held, LINES) do
		table.insert(drawn, (lines.message(row, look, index, "all")))
	end
	return ui.column {
		class = "listing-card-console",
		shrink = false,
		lines.strip(mono(words.title or string.upper(found.named(words, props.source)), nil, "bold"), mono(if detail == "" then label else `{label}, {detail}`), ui.spacer(), ui.row { hug = true, shrink = false, msg = "all", mono("all ›", nil, "bold") }),
		about.first and ui.column { shrink = false, style = { padding = { 3, 8 } }, year_bars { noun = words.one, first = about.first, last = about.last, counts = found.by_year(held, {}), running = now ~= nil, reading = now and now.reading, width = width - 16, cells = true } },
		table.unpack(drawn),
	}
end

local function comfortable(state: State, held: any, props: Props): any
	local label, detail, value = found.progress(held, props.words)
	local total = #held.rows
	local drawn: { any } = {}
	for _, row in first(held, ROWS) do
		table.insert(drawn, mail_row {
			from = row.from or "",
			subject = row.subject,
			unread = row.unread,
			preview = row.text,
			time = row.day,
			attachment = row.files,
			tag = if row.id == held.about.pick then { label = "Best match", icon = "sparkles", tone = "accent" } else nil,
			msg = "all",
		})
	end
	return ui.column {
		class = "listing-card",
		shrink = false,
		ui.column {
			class = "listing-card-head",
			shrink = false,
			if value
				then progress { label = label, detail = detail, value = value, width = math.max(state.width - 30, 80) }
				else ui.row {
					gap = "small",
					align = "center",
					ui.icon { name = if total == 0 then "minus" else "check", size = "small", tone = if total == 0 then "muted" else "success" },
					ui.text { label, size = "small", weight = "medium", truncate = true },
					ui.spacer(),
					ui.text { detail, size = "small", tone = "muted", truncate = true },
				},
		},
		ui.column { gap = "none", shrink = false, table.unpack(drawn) },
		total > 0 and ui.row {
			class = "listing-card-all",
			shrink = false,
			align = "center",
			gap = "small",
			msg = "all",
			ui.text { if total == 1 then "Show it" else `Show all {total}`, size = "small", weight = "medium", tone = "accent" },
			ui.spacer(),
			ui.icon { name = "chevron-right", size = "small", tone = "muted" },
		},
	}
end

-- The window beside the chat has the list: only where the search is.
local function brief(held: any, words: any): any
	local label, detail, value = found.progress(held, words)
	return ui.row {
		gap = "small",
		align = "center",
		shrink = false,
		ui.icon { name = if value then "loader-circle" else "check", size = "small", spin = value ~= nil, tone = if value then "accent" else "muted" },
		ui.text { if detail == "" then label else `{label} · {detail}`, size = "small", tone = "muted", truncate = true },
	}
end

return component {
	title = "Listing Card",
	category = "Lists",
	icon = "mail-search",
	description = "The first rows of a `listing`, the best match on top: how far its search is, and a button to show them all.",
	when = "In a chat, a dashboard or a popover, where a whole `listing` is too much. For the whole list use `listing`.",
	props = {
		["id"] = "one of its own",
		["items"] = "the rows, as `listing` takes them; the parent hears \"all\" when all are asked for",
		["searches"] = "as `listing` takes them; the one running shows its progress",
		["pick"] = "the id of the best match",
		["look"] = "\"comfortable\" (default) or \"console\"",
		["full"] = "there are more than these",
		["words"] = "what rows are called, as `listing` takes it",
		["source"] = "instead of `items`, a provider that sends them",
		["board"] = "with `source`, whose list: a chat's window, `window-<number>`",
		["made"] = "with `source`, a send { to, msg } for when the window with all of them is there",
	},
	styles = {
		[".listing-card"] = { background = "card", border = "all", border_color = "border", radius = 12, gap = 0, clip = true },
		[".listing-card-head"] = { padding = { 12, 14 }, border = "bottom", border_color = "border" },
		[".listing-card-all"] = { padding = { 10, 14 } },
		[".listing-card-all:hover"] = { background = "list-hover" },
		[".listing-card-console"] = { border = "all", border_color = "border", radius = 6, gap = 0, clip = true },
	},
	example = {
		id = "example",
		words = { one = "invoice" },
		items = {
			{ id = 1, from = "Harbour Power", subject = "March electricity", text = "64.20, paid by card", sent = "2026-03-14" },
			{ id = 2, from = "Northwind Air", subject = "Lisbon, two seats", text = "212.00, paid by card", sent = "2025-09-02" },
		},
	},

	init = function(previous: State?, props: Props)
		local key = `{props.id or "card"}/{props.board or ""}`
		local state: State = previous or { key = key, width = 600, heard = 0 }
		state.key, state.problem = key, nil
		return state, if props.source then { tell(props, { watch = true }) } else {}
	end,

	leave = function(_: State, props: Props): { any }
		return if props.source then { tell(props, { leave = true }) } else {}
	end,

	update = function(state: State, msg: any, props: Props)
		if msg == "all" then
			return state, { if props.source then tell(props, { window = true }) else { to = "parent", msg = "all" } }
		elseif type(msg) ~= "table" then
			return state
		elseif msg.listing then
			found.hear(held_by(state.key), msg.listing)
			state.heard += 1
		elseif msg.made then
			state.problem = msg.made.error
			-- It may be there already, and hidden.
			return state, if msg.made.error or not props.made then {} else { props.made }
		elseif msg.measured then
			state.width = math.floor(msg.width or state.width)
		end
		return state
	end,

	build = function(props: Props, state: State)
		local held = held_by(state.key)
		if props.source == nil then
			found.take(held, { items = props.items or NONE, searches = props.searches, pick = props.pick, look = props.look, full = props.full })
		end
		local about = held.about
		-- The app's own question says it is asking, and the agent the rest.
		if about.state ~= "ready" then
			return ui.row { height = 0 }
		end
		local body = if about.beside then brief(held, props.words) elseif about.look == "console" then console(state, held, props) else comfortable(state, held, props)
		return ui.column {
			gap = "small",
			shrink = false,
			body,
			state.problem and ui.text { state.problem, size = "small", tone = "warning", wrap = true },
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
		}
	end,
}
