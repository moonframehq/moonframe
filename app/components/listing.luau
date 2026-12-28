-- A list worth looking through: mail, invoices, orders, issues, whatever has a
-- date, a name and a title. Bars of its years, an inbox of rows and one opened
-- beside them, with the searches that found them when there are any. The rows
-- are `items` in its props, or come from a `source`, a provider that searches.
-- Two looks: `listing-comfortable` and `listing-console`.

local empty_state = use "empty-state"
local listing_comfortable = use "listing-comfortable"
local listing_console = use "listing-console"
local listing_data = use "listing-data"
local found: any = listing_data {}
local listing_threads = use "listing-threads"
local threads: any = listing_threads {}

type Props = {
	id: string?,
	source: string?,
	items: { any }?,
	message: any,
	saved: any,
	searches: { any }?,
	hits: { any }?,
	first: number?,
	last: number?,
	full: boolean?,
	pick: any,
	look: string?,
	words: any,
	empty: { title: string, message: string?, icon: string?, busy: boolean? }?,
	refresh: boolean?,
}

type State = {
	id: string,
	-- Filters: one search, a year, a sender, `file` or `reply`, and words.
	query: number?,
	year: number?,
	from: string?,
	has: string?,
	text: string?,
	finding: boolean?,
	selected: any,
	open: any,
	-- The pick shown by itself, once.
	shown: any,
	-- Shows every search, not the last few.
	every: boolean?,
	-- The console's filters show at the left.
	side: boolean?,
	-- How high the console's open row was dragged.
	tall: number?,
	width: number,
	-- Scrolls the list to a row.
	reveal: any,
	-- The look picked here, where no source keeps it.
	look: string?,
	-- Counts what was heard, so each draws.
	heard: number,
}

-- By the component's id. Not in the state, which Moonframe saves to disk:
-- what is listed may be private, and comes again at each launch.
local boards: { [string]: any } = {}

local NONE: { any } = {}

local function board(state: State): any
	local held = boards[state.id] or found.new()
	boards[state.id] = held
	return held
end

local function tell(props: Props, msg: any): any
	return { to = props.source or "parent", msg = msg }
end

local function clear(state: State)
	state.query, state.year, state.from, state.has, state.text, state.finding = nil, nil, nil, nil, nil, nil
end

-- After a filter changed: what it leaves out is neither selected nor open.
local function settle(state: State)
	local selected, open = false, false
	for _, row in found.shown(board(state), state) do
		selected = selected or row.id == state.selected
		open = open or row.id == state.open
	end
	state.selected = if selected then state.selected else nil
	state.open = if open then state.open else nil
end

-- Those shown, in the order the look draws them: threads keep together.
local function ordered(state: State): { any }
	local held = board(state)
	local rows = found.shown(held, state)
	return if held.about.look == "console" then rows else threads.of(held, rows).rows
end

-- Goes to a row of those shown, and to its place in the list.
local function reveal(state: State, id: any)
	state.selected = id
	for index, row in ordered(state) do
		if row.id == id then
			state.reveal = { row = index, seq = (if state.reveal then state.reveal.seq else 0) + 1 }
		end
	end
end

local function open(state: State, props: Props, id: any): { any }
	reveal(state, id)
	state.open = id
	-- One opened before shows at once, and is asked for again all the same:
	-- the answer reveals its row, once the list made room for it.
	return { tell(props, { open = id }) }
end

local function move(state: State, props: Props, by: number): { any }
	local rows = ordered(state)
	local at = 0
	for index, row in rows do
		at = if row.id == state.selected then index else at
	end
	local row = rows[if at == 0 then 1 else math.clamp(at + by, 1, #rows)]
	if not row then
		return {}
	elseif state.open then
		return open(state, props, row.id)
	end
	reveal(state, row.id)
	return {}
end

-- The next year that has mail, older with -1.
local function step_year(state: State, by: number)
	local held = board(state)
	local counts = found.by_year(held, state)
	local first, last = held.about.first, held.about.last
	if not first then
		return
	end
	local year = state.year or (if by < 0 then last + 1 else first - 1)
	repeat
		year += by
	until counts[year] or year < first or year > last
	state.year = if counts[year] then year else state.year
end

-- A file of the open message, the first one unless said.
local function file(state: State, props: Props, kind: string, place: number?): { any }
	local message = state.open and board(state).open[state.open]
	local files = message and message.files or {}
	local at = place or 1
	if not files[at] or (kind == "show" and not files[at].opens) or (kind == "save" and files[at].saves == false) then
		return {}
	end
	return { tell(props, { [kind] = { id = state.open, file = at } }) }
end

local function hear(state: State, props: Props, said: any): { any }
	local held = board(state)
	if found.hear(held, said) then
		clear(state)
		state.selected, state.open, state.shown = nil, nil, nil
	end
	state.heard += 1
	-- The agent's answer opens by itself, unless the user is reading.
	if said.pick and said.pick ~= state.shown and held.by_id[said.pick] then
		state.shown = said.pick
		if state.open == nil then
			return open(state, props, said.pick)
		end
	end
	return {}
end

local KEYS = {
	j = { move = 1 },
	k = { move = -1 },
	down = { move = 1 },
	up = { move = -1 },
	enter = "enter",
	escape = "close",
	["/"] = "slash",
	["["] = { step = -1 },
	["]"] = { step = 1 },
	a = "all",
	c = "look",
	f = "side",
	o = "first-show",
	r = "refresh",
	s = "first-save",
	x = "stop",
}

-- What there is to show, from the props where no source sends it.
local function listed(state: State, props: Props): any
	local held = board(state)
	if props.source == nil then
		found.take(held, { items = props.items or NONE, searches = props.searches, hits = props.hits, first = props.first, last = props.last, full = props.full, pick = props.pick, message = props.message, saved = props.saved, look = state.look or props.look })
	end
	return held
end

return component {
	title = "Listing",
	category = "Lists",
	icon = "mail-search",
	description = "A list to look through: bars of its years, an inbox of rows and the one opened beside them, with filters, find, keys, search progress and files. Comfortable, or a dense console. It draws `items`, or follows a provider that searches.",
	when = "Whenever something is listed that has dates, names and titles: mail, messages, invoices, orders, issues, search results. For the user's own mail use `account-mail`, which fills one by itself; for the few first rows in a chat or a card use `listing-card`; for a grid of values to sort or edit use `data-table`; for one row in a list of your own use `mail-row`.",
	props = {
		["id"] = "an id of its own",
		["items"] = "the rows: { id, from, subject, text?, sent? (\"2026-03-14\", or with a time), body?, unread?, files? (a paperclip), size? }. Newest first by `sent`; without it, as given. Some 500 at most: more go through a `source`. `body` is all of it, shown when opened",
		["message"] = "the open one where `body` won't do: the parent hears { open = id } and answers with { id, subject, from, email?, to?, cc?, date?, text, cut?, files?, error? }; `files` are { name, size, opens?, saves? }",
		["saved"] = "what became of files, by \"<id>:<place>\": { name, opened?, error? }, after the parent heard { save = { id, file } } or { show = ... }",
		["searches"] = "what was searched for: { text, state (running, done, stopped, failed), found, read, years, reading?, more?, seconds?, error? }; the one running shows its progress, and Stop sends \"stop\"",
		["hits"] = "which search found what: { search's place, row's id } each",
		["first"] = "the oldest year, when it is not the oldest row's",
		["last"] = "the newest year",
		["full"] = "there are more than these",
		["pick"] = "the id of the row to mark as the best match",
		["look"] = "\"comfortable\" (default) or \"console\", until the user picks one",
		["words"] = "what rows are called: { one = \"invoice\", many?, title? (the console's), who? (its FROM), what? (its SUBJECT), source? }",
		["empty"] = "what to say while there are no rows and no search runs: { title, message?, icon?, busy? }, `busy` while it is read, without Refresh",
		["refresh"] = "a button, and `r`, that send \"refresh\"",
		["source"] = "instead of `items`, who sends them a part at a time: a provider such as \"provider:msgvault\", or \"parent\"",
	},
	example = {
		id = "example",
		words = { one = "invoice" },
		items = {
			{ id = 1, from = "Harbour Power", subject = "March electricity", text = "64.20, paid by card", sent = "2026-03-14", body = "Your March bill is 64.20." },
			{ id = 2, from = "Northwind Air", subject = "Lisbon, two seats", text = "212.00, paid by card", sent = "2025-09-02", files = true },
			{ id = 3, from = "Harbour Power", subject = "March electricity", text = "58.75, paid by card", sent = "2025-03-13" },
		},
	},
	usage = [[
local listing = use "listing"
listing {
	id = "invoices",
	words = { one = "invoice", who = "SHOP", what = "FOR" },
	items = {
		{ id = "a1", from = "Harbour Power", subject = "March electricity", text = "64.20", sent = "2026-03-14", body = "Your March bill is 64.20." },
	},
}

-- Where opening one takes asking for it, `update` hears { open = id }:
listing { id = "orders", items = rows, message = state.opened }
]],
	-- What it asks a source to do, such as saving a file, is its user's to say.
	guarded = true,

	init = function(previous: State?, props: Props, restored: boolean)
		local state: State = previous or { id = props.id or "listing", width = 820, heard = 0 }
		if restored then
			-- What it showed comes again; another list may be there now.
			clear(state)
			state.selected, state.open, state.reveal = nil, nil, nil
		end
		return state, if props.source then { tell(props, { watch = true }) } else {}
	end,

	leave = function(_: State, props: Props): { any }
		return if props.source then { tell(props, { leave = true }) } else {}
	end,

	update = function(state: State, msg: any, props: Props)
		local held = listed(state, props)
		if msg == "enter" then
			return state, if state.selected then open(state, props, state.selected) else move(state, props, 0)
		elseif msg == "close" then
			if state.finding then
				state.finding, state.text = nil, nil
			elseif state.open then
				state.open = nil
			else
				clear(state)
			end
		elseif msg == "slash" then
			state.finding = true
		elseif msg == "all" then
			clear(state)
		elseif msg == "every" then
			state.every = true
		elseif msg == "side" then
			state.side = not state.side
		elseif msg == "look" then
			local look = if held.about.look == "console" then "comfortable" else "console"
			if props.source then
				return state, { tell(props, { look = look }) }
			end
			state.look = look
		elseif msg == "stop" then
			return state, if props.source then { tell(props, { stop = true }) } elseif found.running(held) then { tell(props, "stop") } else {}
		elseif msg == "refresh" then
			return state, if props.refresh then { tell(props, "refresh") } else {}
		elseif msg == "first-show" or msg == "first-save" then
			return state, file(state, props, string.sub(msg, 7))
		elseif type(msg) ~= "table" then
			return state
		elseif msg.listing then
			return state, hear(state, props, msg.listing)
		elseif msg.message then
			held.open[msg.message.id] = msg.message
			if state.open == msg.message.id then
				-- The list is shorter with a row open under it.
				reveal(state, state.open)
			end
			state.heard += 1
		elseif msg.file then
			held.files[`{msg.file.id}:{msg.file.place}`] = msg.file
			state.heard += 1
		elseif msg.msg == "find" then
			state.text = msg.value
			settle(state)
		elseif msg.msg == "found" then
			state.finding = (msg.value or "") ~= "" or nil
			return state, move(state, props, 0)
		elseif msg.msg == "sized" then
			-- The open row's pane, under the list's; 0 while hidden.
			local tall = msg.sizes[2]
			state.tall = if tall and tall > 0 then tall else state.tall
		elseif msg.measured then
			state.width = math.floor(msg.width or state.width)
		elseif msg.move then
			return state, move(state, props, msg.move)
		elseif msg.step then
			step_year(state, msg.step)
			settle(state)
		elseif msg.open then
			return state, open(state, props, msg.open)
		elseif msg.save then
			return state, file(state, props, "save", msg.save)
		elseif msg.show then
			return state, file(state, props, "show", msg.show)
		else
			for _, name in { "query", "year", "from", "has" } do
				if msg[name] then
					(state :: any)[name] = if (state :: any)[name] == msg[name] then nil else msg[name]
				end
			end
			settle(state)
		end
		return state
	end,

	build = function(props: Props, state: State)
		local held = listed(state, props)
		local name = found.named(props.words, props.source)
		local title, message = found.without(held.about, name)
		local icon = "mail-search"
		if #held.rows == 0 and props.empty and not found.running(held) then
			title, message, icon = props.empty.title, props.empty.message, props.empty.icon or icon
		end
		if title or held.about.state == "loading" then
			local again = title ~= nil and props.refresh == true and not (props.empty and props.empty.busy)
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				-- What is new, or what works again, is asked for from here too.
				keys = if again then { r = "refresh" } else nil,
				once = if again then { "r" } else nil,
				title and empty_state { icon = icon, title = title, message = message, action = if again then "Refresh" else nil, msg = "refresh" },
			}
		end
		local row = state.open and held.by_id[state.open]
		local shown: any = nil
		if row then
			-- Its first line is known before all of it comes.
			shown = held.open[row.id] or { id = row.id, subject = row.subject, from = row.from, date = row.day, text = row.body }
		end
		local view = { held = held, state = state, rows = found.shown(held, state), open = shown, width = state.width, words = props.words, name = name, refresh = props.refresh }
		return ui.column {
			grow = true,
			gap = "none",
			keys = KEYS,
			once = { "a", "c", "f", "o", "r", "s", "x" },
			if held.about.look == "console" then listing_console(view) else listing_comfortable(view),
			-- Only says how wide it is; it draws nothing.
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
		}
	end,
}
