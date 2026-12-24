-- In a chat, where its agent's msgvault search is and the first of what it
-- found, with a button for all of it in the chat's window. Once that window
-- shows the list, one line. The shell draws it (components/simple-chat), as
-- the provider lets only the shell name a chat.

local mail_found = use "mail-found"
local mail_lines = use "mail-lines"
local mail_row = use "mail-row"
local mail_years = use "mail-years"
local progress = use "progress"
local found: any = mail_found {}
local lines: any = mail_lines {}
local mono = lines.mono

type Props = { id: string?, window: string }
type State = { window: string, width: number, heard: number, problem: string? }

-- How many messages it shows, in each look.
local ROWS, LINES = 4, 11

-- By the chat's window; never in the state, which is saved to disk.
local boards: { [string]: any } = {}

local function board(window: string): any
	local held = boards[window] or found.new()
	boards[window] = held
	return held
end

local function tell(state: State, msg: any): any
	msg.board = state.window
	return { to = "provider:msgvault", msg = msg }
end

-- The first ones, with the agent's pick on top.
local function first(held: any, most: number): { any }
	local pick = held.by_id[held.mail.pick or 0]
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

local function console(state: State, held: any): any
	local mail = held.mail
	local now = found.running(held)
	local label, detail = found.progress(held)
	local width = state.width - 2
	local look = { narrow = width < 520, pick = mail.pick, selected = mail.pick }
	local drawn: { any } = {}
	for index, row in first(held, LINES) do
		table.insert(drawn, (lines.message(row, look, index, "all")))
	end
	return ui.column {
		class = "mail-card-console",
		shrink = false,
		lines.strip(mono("MSGVAULT", nil, "bold"), mono(`{label}, {detail}`), ui.spacer(), ui.row { hug = true, shrink = false, msg = "all", mono("window ›", nil, "bold") }),
		mail.first and ui.column { shrink = false, style = { padding = { 3, 8 } }, mail_years { first = mail.first, last = mail.last, counts = found.by_year(held, {}), running = now ~= nil, reading = now and now.reading, width = width - 16, cells = true } },
		table.unpack(drawn),
	}
end

local function comfortable(state: State, held: any): any
	local label, detail, value = found.progress(held)
	local total = #held.rows
	local drawn: { any } = {}
	for _, row in first(held, ROWS) do
		table.insert(drawn, mail_row {
			from = row.from,
			subject = row.subject,
			preview = row.text,
			time = row.day,
			attachment = row.files,
			tag = if row.id == held.mail.pick then { label = "Best match", icon = "sparkles", tone = "accent" } else nil,
			msg = "all",
		})
	end
	return ui.column {
		class = "mail-card",
		shrink = false,
		ui.column {
			class = "mail-card-head",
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
			class = "mail-card-all",
			shrink = false,
			align = "center",
			gap = "small",
			msg = "all",
			ui.text { if total == 1 then "Show it in a window" else `Show all {total} in a window`, size = "small", weight = "medium", tone = "accent" },
			ui.spacer(),
			ui.icon { name = "chevron-right", size = "small", tone = "muted" },
		},
	}
end

-- The window beside the chat has the list: only where the search is.
local function brief(held: any): any
	local label, detail, value = found.progress(held)
	return ui.row {
		gap = "small",
		align = "center",
		shrink = false,
		ui.icon { name = if value then "loader-circle" else "check", size = "small", spin = value ~= nil, tone = if value then "accent" else "muted" },
		ui.text { `{label} · {detail}`, size = "small", tone = "muted", truncate = true },
	}
end

return component {
	title = "Mail Card",
	category = "Simple",
	icon = "mail-search",
	description = "A chat's msgvault search: how far through the years it is, the first messages found, and a button to show them all in the chat's window.",
	when = "Simple's own chat only, after the agent's search.",
	props = {
		["id"] = "one per chat",
		["window"] = "the chat's window, `window-<number>`",
	},
	styles = {
		[".mail-card"] = { background = "card", border = "all", border_color = "border", radius = 12, gap = 0, clip = true },
		[".mail-card-head"] = { padding = { 12, 14 }, border = "bottom", border_color = "border" },
		[".mail-card-all"] = { padding = { 10, 14 } },
		[".mail-card-all:hover"] = { background = "list-hover" },
		[".mail-card-console"] = { border = "all", border_color = "border", radius = 6, gap = 0, clip = true },
	},
	example = { id = "example", window = "window-1" },

	init = function(previous: State?, props: Props)
		local state: State = previous or { window = props.window, width = 600, heard = 0 }
		state.window = props.window
		state.problem = nil
		return state, { tell(state, { watch = true }) }
	end,

	leave = function(state: State): { any }
		return { tell(state, { leave = true }) }
	end,

	update = function(state: State, msg: any)
		if msg == "all" then
			return state, { tell(state, { window = true }) }
		elseif type(msg) ~= "table" then
			return state
		elseif msg.mail then
			found.hear(board(state.window), msg.mail)
			state.heard += 1
		elseif msg.made then
			state.problem = msg.made.error
			-- It may be there already, and hidden.
			return state, if msg.made.error then nil else { { to = "shell", msg = "show-window" } }
		elseif msg.measured then
			state.width = math.floor(msg.width or state.width)
		end
		return state
	end,

	build = function(_: Props, state: State)
		local held = board(state.window)
		local mail = held.mail
		-- The app's own question says it is asking, and the agent the rest.
		if mail.state ~= "ready" then
			return ui.row { height = 0 }
		end
		local body = if mail.beside then brief(held) elseif mail.look == "console" then console(state, held) else comfortable(state, held)
		return ui.column {
			gap = "small",
			shrink = false,
			body,
			state.problem and ui.text { state.problem, size = "small", tone = "warning", wrap = true },
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
		}
	end,
}
