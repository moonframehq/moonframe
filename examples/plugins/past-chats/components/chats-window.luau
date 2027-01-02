-- Every chat the user had with an agent: Simple's, and those of the apps on
-- this computer that keep theirs (Claude Code, Codex and others), read where
-- they are. A table with a bar a day or a month, a search of what was said, a
-- chat to read beside it, and every filter in a sidebar.
--
-- It asks two providers, `chat` for Simple's and `past` for the others, which
-- answer this component and not the window that draws it (their `components`).
-- What they say stays in this file's own Luau: the state is saved to disk, and
-- a chat with another app is not Simple's to keep.

local chats_data = use "chats-data"
local chats_filters = use "chats-filters"
local chats_reader = use "chats-reader"
local chats_table = use "chats-table"
local empty_state = use "empty-state"
local history_watch = use "history-watch"
local icon_button = use "icon-button"
local segmented = use "segmented"
local chats: any = chats_data {}

type Props = { id: string?, days: number?, from: string?, to: string?, look: string?, words: string?, project: string? }

type State = {
	id: string,
	-- How many days back, 0 for all; nil for `from` and `to`.
	days: number?,
	from: string?,
	to: string?,
	-- What the props asked for last, so that an agent's edit is followed.
	asked: string,
	-- The apps left out.
	off: { [string]: boolean },
	-- The filters show at the left.
	side: boolean,
	-- Numbers the questions, so an answer to an older one is dropped.
	seq: number,
	-- The same for the pages of Simple's own chats, which are asked for alone
	-- when one of them goes on.
	turn: number,
	-- The number of the last thing the shell was asked on `simple/open`.
	shell: number,
	-- Counts what was heard, so each draws.
	heard: number,
}

type View = {
	held: any,
	-- Of Simple's own: the first page came, the `next` of the last page that
	-- did and how old its last chat is, and the `after` of the one asked for.
	own_known: boolean,
	own_next: string?,
	own_last: number,
	own_after: string?,
	own_pending: boolean?,
	own_cutoff: number?,
	title: string,
	words: string,
	project: string,
	-- The day or month picked.
	bar: string?,
	-- The other apps' answer: how far it got, and whether it is all in.
	progress: any,
	-- What is shown is of an older question, until the first answer.
	stale: boolean,
	scan: ("running" | "dirty" | "stopped")?,
	replace_others: boolean?,
	loaded: boolean,
	problem: string?,
	wrong: string?,
	revision: any,
	deletions: number?,
	-- The rows in sight, and those whose messages were asked to be counted.
	first: number,
	last: number,
	counting: { [string]: boolean },
	open: any,
	page: any,
	page_problem: string?,
	going: boolean,
	at: number?,
	reveal: { row: number, seq: number }?,
}

-- By the component's id.
local views: { [string]: View } = {}

local TALL = 34
-- The most of Simple's own one answer brings.
local PAGE = 200
-- Shorter words are in nearly every chat.
local SHORT = 2

local SPANS = {
	{ id = "1", label = "Today" },
	{ id = "7", label = "7 Days" },
	{ id = "30", label = "30 Days" },
	{ id = "0", label = "All" },
}

local function wanted(props: Props): string
	return `{props.days}|{props.from}|{props.to}|{props.words}|{props.project}`
end

local function view_of(state: State, props: Props): View
	local view = views[state.id]
	if not view then
		view = { held = chats.new(), own_known = false, own_last = 0, title = "", words = props.words or "", project = props.project or "", stale = false, loaded = false, first = 1, last = 0, counting = {}, going = false } :: View
		views[state.id] = view
	end
	return view
end

local function searching(view: View): boolean
	return (utf8.len(view.words) or 0) >= SHORT
end

local function settle(state: State, view: View)
	local own = #view.held.own
	chats.settle(view.held, { days = state.days, from = state.from, to = state.to, off = state.off, title = view.title, project = view.project, bar = view.bar })
	if #view.held.own < own then
		view.own_cutoff = view.held.floor
	end
	view.at = nil
	for index, chat in view.held.shown do
		if view.open and chat.id == view.open.id then
			view.at = index
		end
	end
end

local function dated(state: State, msg: any): any
	if state.days == nil then
		msg.from, msg.to = state.from, state.to
	elseif state.days > 0 then
		msg.days = state.days
	end
	return msg
end

-- Simple's own, or those in which the words were said: the page after the
-- one whose `next` is `after`, or the first.
local function ask_own(state: State, view: View, after: string?): any
	state.turn += 1
	view.own_after, view.own_pending = after, true
	local msg: any = { limit = PAGE, after = after, id = `own:{state.turn}` }
	if searching(view) then
		msg.search = view.words
	else
		msg.history = "recent"
	end
	return { to = "provider:chat", msg = dated(state, msg) }
end

local function ask_past(state: State, view: View): any
	state.seq += 1
	view.scan, view.replace_others = "running", true
	return { to = "provider:past", msg = dated(state, { find = true, watch = true, words = if searching(view) then view.words else nil, id = `others:{state.seq}` }) }
end

local function ask(state: State, view: View): { any }
	view.stale, view.progress, view.problem, view.counting = true, nil, nil, {}
	view.own_known, view.own_next, view.own_last, view.own_cutoff = false, nil, 0, nil
	return { ask_own(state, view), ask_past(state, view) }
end

-- The combined limit can cut through a Simple page, even its last one.
-- A cursor beyond that page would skip discarded rows when space opens.
local function more_own(state: State, view: View, asks: { any })
	if view.own_pending then
		return
	end
	local floor = view.held.floor
	if view.own_cutoff and (not floor or floor < view.own_cutoff) then
		view.own_known, view.own_next, view.own_last, view.own_cutoff = false, nil, 0, nil
		table.insert(asks, ask_own(state, view))
	elseif view.own_next and (not floor or view.own_last >= floor) then
		table.insert(asks, ask_own(state, view, view.own_next))
	end
end

-- Continuous writes must let the current scan reach its oldest matches.
local function finished(state: State, view: View, asks: { any }): { any }
	if view.scan == "dirty" then
		table.insert(asks, ask_past(state, view))
	else
		view.scan = nil
	end
	return asks
end

-- What the props ask for, where they changed.
local function follow(state: State, props: Props)
	state.asked = wanted(props)
	state.from, state.to = props.from, props.to
	state.days = if props.from or props.to then nil else props.days or 7
	local view = view_of(state, props)
	view.bar, view.words, view.project = nil, props.words or "", props.project or ""
end

local function own_row(row: any): any
	return {
		id = `simple:{row.chat}`,
		app = "simple",
		name = "Simple",
		title = if row.title and row.title ~= "" then row.title else "New chat",
		project = row.folder_name,
		at = row.at or "",
		updated = row.updated or 0,
		messages = row.messages,
		unread = row.unread,
		window = tonumber(string.match(row.cwd or "", "window%-(%d+)$") or ""),
		before = row.before,
		found = row.found,
		after = row.after,
	}
end

-- Empties what an older question brought, as the first answer to a newer comes.
local function begin(view: View)
	if view.stale then
		view.stale = false
		view.held.own, view.held.others = {}, {}
		view.held.floor = nil
	end
	view.loaded = true
end

-- Takes in a page of Simple's own chats.
local function take_own(view: View, rows: { any }, after: string?)
	local own: { any } = {}
	for _, row in rows do
		table.insert(own, own_row(row))
	end
	local last = own[#own]
	if view.own_after then
		-- As one was deleted, the first page asked again reaches into this.
		local there: { [string]: boolean } = {}
		for _, chat in view.held.own do
			there[chat.id] = true
		end
		for _, chat in own do
			if not there[chat.id] then
				table.insert(view.held.own, chat)
			end
		end
		view.own_next = after
	elseif view.own_known and after and last then
		-- Asked again as one went on, which made it the newest: those older
		-- than this page are as they were.
		local there: { [string]: boolean } = {}
		for _, chat in own do
			there[chat.id] = true
		end
		for _, chat in view.held.own do
			if chat.updated <= last.updated and not there[chat.id] then
				table.insert(own, chat)
			end
		end
		view.held.own = own
	else
		view.held.own, view.own_next = own, after
	end
	if last and (view.own_after or not view.own_known) then
		view.own_last = last.updated
	end
	view.own_known = true
end

-- Asks how many messages the rows in sight have, where nobody counted yet.
local function count(view: View): { any }
	local names: { string } = {}
	for index = view.first, math.min(view.last, #view.held.shown) do
		local chat = view.held.shown[index]
		if chat and chat.app ~= "simple" and not chat.messages and not view.counting[chat.id] then
			view.counting[chat.id] = true
			table.insert(names, chat.id)
		end
	end
	return if #names > 0 then { { to = "provider:past", msg = { count = names } } } else {}
end

local function read(state: State, view: View, at: number?): { any }
	local chat = view.open
	local id = `read:{chat.id}:{at or "found"}`
	local words = if searching(view) then view.words else nil
	view.page_problem = nil
	if chat.app == "simple" then
		return { { to = "provider:chat", msg = { read_chat = string.sub(chat.id, 8), words = words, at = at, id = id } } }
	end
	return { { to = "provider:past", msg = { read = { app = chat.app, session = chat.session, computer = chat.computer }, words = words, at = at, id = id } } }
end

local function open(state: State, view: View, index: number): { any }
	local chat = view.held.shown[index]
	if not chat then
		return {}
	end
	view.at, view.reveal = index, { row = index, seq = (if view.reveal then view.reveal.seq else 0) + 1 }
	view.open, view.page, view.going = chat, nil, false
	return read(state, view)
end

local function answered(state: State, view: View, msg: any): { any }?
	if msg.reply == `own:{state.turn}` then
		view.own_pending = false
		if not msg.ok then
			view.problem = msg.error or "Your chats can't be read."
			return nil
		end
		begin(view)
		view.held.today = msg.today or view.held.today
		-- A removal invalidates all pages, including one still on its way.
		local removed = msg.deletions ~= view.deletions
		if removed and view.own_after then
			return { ask_own(state, view) }
		end
		-- Older providers can't distinguish removals from ordinary updates.
		if removed or (not view.own_after and msg.deletions == nil) then
			view.own_known, view.own_next, view.own_last, view.own_cutoff = false, nil, 0, nil
		end
		view.deletions = msg.deletions
		take_own(view, msg.rows or msg.hits or {}, msg.next)
		settle(state, view)
		local asks = count(view)
		more_own(state, view, asks)
		return asks
	elseif msg.reply == `others:{state.seq}` and view.scan ~= "stopped" then
		if not msg.ok then
			return finished(state, view, {})
		end
		begin(view)
		if view.replace_others then
			view.held.others, view.held.floor, view.counting = {}, nil, {}
			view.replace_others = false
		end
		view.held.today = msg.today or view.held.today
		view.progress = { looked = msg.looked, total = msg.total, reached = msg.reached, done = msg.done, more = msg.more }
		for _, row in msg.rows or {} do
			-- The same chat may be on two computers.
			row.id = if row.computer then `{row.app}@{row.computer}:{row.session}` else `{row.app}:{row.session}`
			if row.host then
				row.project = `{row.project} on {row.host}`
			end
			table.insert(view.held.others, row)
		end
		settle(state, view)
		local asks = count(view)
		local floor = view.held.floor
		if floor and msg.reached_at and msg.reached_at < floor and not msg.done then
			-- Those still to come are older than any there is room for.
			view.progress.done = true
			table.insert(asks, { to = "provider:past", msg = { stop = true } })
		end
		if not view.progress.done then
			return asks
		end
		more_own(state, view, asks)
		return finished(state, view, asks)
	elseif msg.action == "count" and msg.ok then
		for _, chat in view.held.others do
			chat.messages = msg.counts[chat.id] or chat.messages
		end
		return nil
	elseif msg.action == "read" or msg.action == "read_chat" then
		if view.open and string.sub(msg.reply, 1, #view.open.id + 6) == `read:{view.open.id}:` then
			view.page = if msg.ok then msg else nil
			view.page_problem = if msg.ok then nil else msg.error
		end
		return nil
	elseif msg.action == "carry_on" then
		view.going = msg.ok == true
		view.page_problem = if msg.ok then nil else msg.error
		return nil
	end
	return nil
end

-- A field was typed in, here or in the sidebar.
local function typed(state: State, view: View, field: string, value: string): { any }?
	view.wrong = nil
	if field == "words" then
		if value == view.words then
			return nil
		end
		local before = searching(view)
		view.words, view.bar = value, nil
		return if before or searching(view) then ask(state, view) else nil
	elseif field == "from" or field == "to" then
		local date = if string.find(value, "%S") then chats.read_date(value) else nil
		if not date and string.find(value, "%S") then
			view.wrong = "Write a date as 2026-12-01."
			return nil
		elseif date == (state :: any)[field] then
			return nil
		end
		(state :: any)[field] = date
		if state.from and state.to and state.from > state.to then
			state.from, state.to = state.to, state.from
		end
		state.days, view.bar = if state.from or state.to then nil else 0, nil
		return ask(state, view)
	end
	(view :: any)[field] = value
	settle(state, view)
	return count(view)
end

local function bars(state: State, view: View): any
	local list: { any } = view.held.bars
	local most = 1
	for _, bar in list do
		most = math.max(most, bar.count)
	end
	local few = #list <= 12
	local progress = view.progress
	local looking = progress and not progress.done and searching(view)
	local reached: string? = looking and progress.reached or nil
	local drawn: { any } = {}
	for index, bar in list do
		local on = view.bar == bar.key
		local labelled = few or (#list - index) % 3 == 0
		-- Newest first, so a search gets to the bars from the right.
		local here = reached ~= nil and string.sub(reached, 1, #bar.key) == bar.key
		local ahead = looking and not here and (reached == nil or bar.key < reached)
		table.insert(drawn, ui.column {
			key = bar.key,
			class = "chats-window-day",
			grow = true,
			gap = "none",
			align = "center",
			selected = on,
			msg = if bar.count > 0 or on then { bar = bar.key } else nil,
			tooltip = `{bar.name}: {chats.plural(bar.count, "chat")}`,
			ui.column {
				height = TALL + 16,
				justify = "end",
				align = "center",
				gap = "none",
				shrink = false,
				few and bar.count > 0 and ui.text { tostring(bar.count), size = 10, tone = "muted" },
				ui.row {
					width = if few then 24 else 8,
					height = if bar.count > 0 then 4 + math.floor((TALL - 4) * bar.count / most) else 2,
					shrink = false,
					style = { radius = 3, background = if bar.count == 0 then "muted-foreground/20" elseif view.bar and not on then "accent/35" else "accent" },
				},
			},
			looking and ui.row { height = 3, width = if few then 40 else 10, shrink = false, style = { margin = { 4, 0, 1, 0 }, radius = 2, background = if ahead then "muted-foreground/20" elseif here then "accent/50" else "accent" } },
			ui.row {
				height = 16,
				shrink = false,
				justify = "center",
				labelled and ui.text { bar.label, size = 10, weight = if on then "semibold" else "normal", tone = if on then nil else "muted" },
			},
		})
	end
	return ui.row { shrink = false, gap = "none", table.unpack(drawn) }
end

local function sources(state: State, view: View): any
	local drawn: { any } = {}
	local out = next(state.off) ~= nil
	for _, app in view.held.apps do
		local on = out and not state.off[app.id]
		table.insert(drawn, ui.row {
			key = app.id,
			class = "chats-window-app",
			hug = true,
			shrink = false,
			align = "center",
			selected = on,
			msg = { only = app.id },
			tooltip = if on then "Show every app" else `Only {app.name}`,
			ui.row { width = 8, height = 8, shrink = false, style = { background = chats.color(app.id), radius = 4 } },
			ui.text { app.name, size = "small" },
			ui.text { tostring(app.count), size = "small", tone = "muted" },
		})
	end
	return ui.row { shrink = false, gap = "small", wrap = true, table.unpack(drawn) }
end

local function field(id: string, icon: string, value: string, hint: string, width: number?): any
	return ui.row {
		class = "chats-window-field",
		width = width,
		grow = width == nil,
		height = 32,
		shrink = false,
		align = "center",
		ui.icon { name = icon :: any, size = "small", tone = "muted" },
		ui.input {
			id = id,
			class = "chats-window-input",
			grow = true,
			value = value,
			placeholder = hint,
			change = { field = id },
			submit = "choose",
			keys = { up = "up", down = "down", escape = "escape" },
		},
	}
end

-- What is listed, in words, and how far a look got.
local function status(view: View): (string, string?)
	local shown = #view.held.shown
	local progress = view.progress
	if progress and not progress.done then
		local far = if progress.total > 0 then `{math.floor(100 * progress.looked / progress.total)}%` else nil
		return if searching(view) then "Searching what was said" else "Looking for your chats", `{far or ""} · {chats.plural(shown, "chat")} so far`
	end
	return chats.plural(shown, "chat"), if view.held.floor or (progress and progress.more) then "Only the newest are here; pick fewer days for older ones" else nil
end

return component {
	title = "Chats Window",
	category = "Simple",
	icon = "messages-square",
	description = "Every chat the user had with an agent, live: Simple's own, and those Claude Code, Codex, Copilot, Gemini, OpenCode and Pi keep on this computer. A table with a bar a day or month, a search of what was said, filters, and a chat to read beside it.",
	when = "Seeing, finding or reading the user's chats in a window of Simple. For any other list use `listing`.",
	props = {
		["id"] = "an id of its own",
		["days"] = "how many days back, today among them: 1, 7 (default) or 30; 0 for every chat",
		["from"] = "instead of `days`, the first date: \"2026-12-01\"",
		["to"] = "the last date, today unless said",
		["words"] = "words to search for as it opens, said anywhere in a chat",
		["project"] = "a project, or part of its name, to start with",
		["look"] = "\"console\" (default), dense lines, or \"comfortable\". The window has no button for it: the user asks",
	},
	styles = {
		[".chats-window-head"] = { gap = 10, padding = { 12, 16, 8, 16 }, border = "bottom", border_color = "border" },
		[".chats-window-day"] = { radius = 6, padding = { 2, 0 } },
		[".chats-window-day:hover"] = { background = "list-hover" },
		[".chats-window-day:selected"] = { background = "accent/10" },
		[".chats-window-field"] = { gap = 8, padding = { 0, 10 }, border = "all", border_color = "border", radius = 8, background = "card" },
		[".chats-window-input"] = { background = "#00000000", border = "none", padding = { 4, 0 } },
		[".chats-window-app"] = { gap = 6, padding = { 4, 9 }, radius = 7, border = "all", border_color = "border" },
		[".chats-window-app:hover"] = { background = "list-hover" },
		[".chats-window-app:selected"] = { background = "accent/10", border_color = "accent" },
	},
	example = { id = "example", days = 7 },

	-- An agent wrote the window that draws it. That gets nothing said in a
	-- chat, and can't press its buttons, such as the one that starts an agent.
	guarded = "alone",

	subscribe = { "simple/chats" },

	init = function(previous: State?, props: Props)
		local state: State = previous or { id = props.id or "chats", days = 7, asked = "", off = {}, side = false, seq = 0, turn = 0, shell = 0, heard = 0 }
		-- One a version before this kept has less.
		state.off, state.turn = state.off or {}, state.turn or 0
		if state.asked ~= wanted(props) then
			follow(state, props)
		end
		return state
	end,

	update = function(state: State, msg: any, props: Props): (State, { any }?)
		local view = view_of(state, props)
		state.heard += 1
		if msg == "past-changed" then
			if view.scan == "stopped" then
				return state, nil
			elseif view.scan then
				view.scan = "dirty"
				return state, nil
			end
			return state, { ask_past(state, view) }
		elseif msg == "again" then
			if state.asked ~= wanted(props) then
				follow(state, props)
			end
			return state, ask(state, view)
		elseif msg == "side" then
			state.side = not state.side
		elseif msg == "clear" then
			view.title, view.project, view.bar, state.off = "", "", nil, {}
			if searching(view) then
				view.words = ""
				return state, ask(state, view)
			end
			view.words = ""
			settle(state, view)
			return state, count(view)
		elseif msg == "stop" then
			view.scan = "stopped"
			if view.progress then
				view.progress.done = true
			end
			return state, { { to = "provider:past", msg = { stop = true } } }
		elseif msg == "escape" and view.open == nil and view.words ~= "" then
			return state, typed(state, view, "words", "")
		elseif msg == "close" or msg == "escape" then
			view.open, view.page, view.at = nil, nil, nil
		elseif msg == "up" or msg == "down" then
			local at = (view.at or 0) + (if msg == "up" then -1 else 1)
			return state, open(state, view, math.clamp(at, 1, math.max(#view.held.shown, 1)))
		elseif msg == "choose" then
			return state, if view.open then nil else open(state, view, 1)
		elseif msg == "go-on" and view.open then
			local chat = view.open
			if chat.app ~= "simple" then
				view.going = true
				return state, { { to = "provider:past", msg = { carry_on = { app = chat.app, session = chat.session, computer = chat.computer } } } }
			end
			state.shell += 1
			return state, { { to = "topic:simple/open", msg = { n = state.shell, chat = string.sub(chat.id, 8), window = chat.window, title = chat.title } } }
		elseif type(msg) ~= "table" then
			return state, nil
		elseif msg.topic == "simple/chats" then
			state.shell = (msg.value and msg.value.heard) or 0
		elseif msg.went_on then
			-- A chat of Simple's went on. The first is what was just asked for.
			local before = view.revision
			view.revision = msg.went_on
			if before and before ~= msg.went_on then
				return state, { ask_own(state, view) }
			end
		elseif msg.reply then
			return state, answered(state, view, msg)
		elseif msg.msg == "rows" then
			view.first, view.last = msg.first or 1, msg.last or 0
			return state, count(view)
		elseif msg.field then
			return state, typed(state, view, msg.field, msg.value or "")
		elseif msg.select then
			if msg.select ~= "dates" then
				state.days, state.from, state.to, view.bar = tonumber(msg.select), nil, nil, nil
				return state, ask(state, view)
			end
		elseif msg.bar then
			view.bar = if view.bar == msg.bar then nil else msg.bar
			settle(state, view)
			return state, count(view)
		elseif msg.only then
			local alone = next(state.off) ~= nil and not state.off[msg.only]
			state.off = {}
			for _, app in if alone then {} else view.held.apps do
				state.off[app.id] = if app.id ~= msg.only then true else nil
			end
			settle(state, view)
			return state, count(view)
		elseif msg.tick then
			state.off[msg.tick] = if state.off[msg.tick] then nil else true
			settle(state, view)
			return state, count(view)
		elseif msg.page and view.open then
			return state, read(state, view, msg.page)
		elseif msg.msg == "link" then
			if string.match(msg.url or "", "^https?://") then
				return state, { { to = "app:open", msg = msg.url } }
			end
		elseif msg.open then
			for index, chat in view.held.shown do
				if chat.id == msg.open then
					return state, open(state, view, index)
				end
			end
		end
		return state, nil
	end,

	build = function(props: Props, state: State, app: any)
		local view = view_of(state, props)
		local service = app and app.chat
		local revision = service and service.history and service.history.revision
		-- A view can't send: these do, as each is first drawn.
		local watch = ui.row {
			height = 0,
			shrink = false,
			gap = "none",
			history_watch { id = `ask-{string.sub((string.gsub(wanted(props), "%W+", "-")), 1, 48)}`, msg = "again" },
			revision and history_watch { id = `revision-{revision % 97}`, msg = { went_on = revision } },
		}
		if view.problem or not view.loaded then
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				watch,
				ui.row {
					class = "chats-window-head", align = "center", shrink = false,
					field("words", "search", view.words, "Search what was said"),
					field("project", "folder", view.project, "Any project", 150),
				},
				if view.problem then empty_state { icon = "messages-square", title = "No chats to show", message = view.problem, action = "Try Again", msg = "again" } else ui.text { "Looking for your chats…", tone = "muted" },
			}
		end
		local held = view.held
		local spans = table.clone(SPANS)
		if state.days == nil then
			table.insert(spans, 1, { id = "dates", label = `{state.from or "…"} – {state.to or "today"}` })
		end
		local label, more = status(view)
		local looking = view.progress ~= nil and not view.progress.done
		local filters = (if next(state.off) then 1 else 0) + (if view.title ~= "" then 1 else 0) + (if view.project ~= "" then 1 else 0)
		local narrowed = filters > 0 or view.bar ~= nil or view.words ~= ""
		local chat = view.open
		local stuck: string? = nil
		if chat and chat.gone then
			stuck = "Its folder is gone"
		elseif chat and chat.host then
			stuck = `Go on with it on {chat.host}`
		elseif chat and chat.app == "simple" and not chat.window then
			stuck = "Open it from Earlier Chats"
		end
		local list = #held.shown > 0
				and chats_table {
					id = state.id,
					rows = held.shown,
					today = held.today,
					selected = chat and chat.id,
					look = props.look,
					narrow = chat ~= nil,
					reveal = view.reveal,
				}
			or ui.column {
				grow = true,
				align = "center",
				justify = "center",
				not looking and empty_state {
					icon = "messages-square",
					title = if narrowed then "No chat matches" else "No chats in these days",
					message = if narrowed then "Try fewer words or filters." else "Pick more days to see older ones.",
				},
			}
		local main = ui.column {
			grow = true,
			gap = "none",
			watch,
			ui.column {
				class = "chats-window-head",
				shrink = false,
				ui.row {
					align = "center",
					gap = "small",
					shrink = false,
					icon_button { icon = "sliders-horizontal", size = "small", tooltip = if state.side then "Hide the filters" else "Show every filter", active = state.side, badge = if filters > 0 and not state.side then filters else nil, msg = "side" },
					if state.side then ui.spacer() else field("words", "search", view.words, "Search what was said"),
					not state.side and narrowed and field("project", "folder", view.project, "Any project", 150),
					segmented { options = spans, selected = if state.days then tostring(state.days) else "dates", small = true },
				},
				not state.side and sources(state, view),
				ui.row {
					align = "center",
					gap = "small",
					shrink = false,
					height = 26,
					ui.text { label, weight = "semibold", truncate = true },
					more and ui.text { more, size = "small", tone = "muted", truncate = true },
					ui.spacer(),
					looking and ui.button { "Stop", small = true, variant = "outline", msg = "stop" },
					narrowed and ui.button { "Show All", icon = "x", small = true, variant = "outline", msg = "clear" },
				},
				#held.bars > 1 and bars(state, view),
			},
			if chat
				then ui.hsplit {
					id = `{state.id}-read`,
					ui.pane { size = 360, min = 240, gap = "none", list },
					ui.pane { min = 240, gap = "none", chats_reader { chat = chat, page = view.page, problem = view.page_problem, stuck = stuck, going = view.going, today = held.today } },
				}
				else list,
		}
		return ui.row {
			grow = true,
			gap = "none",
			align = "stretch",
			state.side and chats_filters { apps = held.apps, off = state.off, title = view.title, words = view.words, project = view.project, from = state.from, to = state.to, wrong = view.wrong },
			main,
		}
	end,
}
