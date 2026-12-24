-- What the chat's agent found in the user's msgvault archive, as it searches:
-- where it is in the years, every message found, and one opened beside them.
-- It asks the `msgvault` provider, which sends a window what its own chat's
-- searches found and nothing else. Two looks, switched for every chat at
-- once: `mail-comfortable` and `mail-console`.

local empty_state = use "empty-state"
local mail_comfortable = use "mail-comfortable"
local mail_console = use "mail-console"
local mail_found = use "mail-found"
local found: any = mail_found {}

type Props = { id: string? }

type State = {
	id: string,
	-- Filters: one search, a year, a sender, `file` or `reply`, and words.
	query: number?,
	year: number?,
	from: string?,
	has: string?,
	text: string?,
	finding: boolean?,
	selected: number?,
	open: number?,
	-- The pick shown by itself, once.
	shown: number?,
	-- Shows every search, not the last few.
	every: boolean?,
	-- The console's filters show at the left.
	side: boolean?,
	width: number,
	-- Scrolls the list to a row.
	reveal: any,
	-- Counts what was heard, so each draws.
	heard: number,
}

-- By the component's id. Not in the state, which Moonframe saves to disk:
-- the provider reads the mail again at each launch.
local boards: { [string]: any } = {}

local function board(state: State): any
	local held = boards[state.id] or found.new()
	boards[state.id] = held
	return held
end

local function tell(msg: any): any
	return { to = "provider:msgvault", msg = msg }
end

local function clear(state: State)
	state.query, state.year, state.from, state.has, state.text, state.finding = nil, nil, nil, nil, nil, nil
end

-- Goes to a message of those shown, and to its place in the list.
local function reveal(state: State, id: number)
	state.selected = id
	for index, row in found.shown(board(state), state) do
		if row.id == id then
			state.reveal = { row = index, seq = (if state.reveal then state.reveal.seq else 0) + 1 }
		end
	end
end

local function open(state: State, id: number): { any }
	reveal(state, id)
	state.open = id
	-- One opened before shows at once, and is asked for again all the same:
	-- the answer reveals its row, once the list made room for it.
	return { tell { open = id } }
end

local function move(state: State, by: number): { any }
	local rows = found.shown(board(state), state)
	local at = 0
	for index, row in rows do
		at = if row.id == state.selected then index else at
	end
	local row = rows[if at == 0 then 1 else math.clamp(at + by, 1, #rows)]
	if not row then
		return {}
	elseif state.open then
		return open(state, row.id)
	end
	reveal(state, row.id)
	return {}
end

-- The next year that has mail, older with -1.
local function step_year(state: State, by: number)
	local held = board(state)
	local counts = found.by_year(held, state)
	local first, last = held.mail.first, held.mail.last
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
local function file(state: State, kind: string, place: number?): { any }
	local message = state.open and board(state).open[state.open]
	local files = message and message.files or {}
	local at = place or 1
	if not files[at] or (kind == "show" and not files[at].opens) then
		return {}
	end
	return { tell { [kind] = { id = state.open, file = at } } }
end

local function hear(state: State, mail: any): { any }
	local held = board(state)
	if found.hear(held, mail) then
		clear(state)
		state.selected, state.open, state.shown = nil, nil, nil
	end
	state.heard += 1
	-- The agent's answer opens by itself, unless the user is reading.
	if mail.pick and mail.pick ~= state.shown and held.by_id[mail.pick] then
		state.shown = mail.pick
		if state.open == nil then
			return open(state, mail.pick)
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
	s = "first-save",
	x = "stop",
}

return component {
	title = "Mail Window",
	category = "Simple",
	icon = "mail-search",
	description = "What this chat's agent found in the user's msgvault archive, live: progress through the years, an inbox of the messages, and the open one. Comfortable, or a dense console moved through by keys.",
	when = "The window of a chat whose agent searches msgvault with `mail_search`. For mail an agent writes itself use `mail-row` in a list.",
	props = {
		["id"] = "an id of its own",
	},
	example = { id = "example" },

	init = function(previous: State?, props: Props, restored: boolean)
		local state: State = previous or { id = props.id or "mail", width = 820, heard = 0 }
		if restored then
			-- What it showed is read again; another list may be there now.
			clear(state)
			state.selected, state.open, state.reveal = nil, nil, nil
		end
		return state, { tell { watch = true } }
	end,

	leave = function(): { any }
		return { tell { leave = true } }
	end,

	update = function(state: State, msg: any)
		local held = board(state)
		if msg == "enter" then
			return state, if state.selected then open(state, state.selected) else move(state, 0)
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
			return state, { tell { look = if held.mail.look == "console" then "comfortable" else "console" } }
		elseif msg == "stop" then
			return state, { tell { stop = true } }
		elseif msg == "first-show" or msg == "first-save" then
			return state, file(state, string.sub(msg, 7))
		elseif type(msg) ~= "table" then
			return state
		elseif msg.mail then
			return state, hear(state, msg.mail)
		elseif msg.message then
			held.open[msg.message.id] = msg.message
			if state.open == msg.message.id then
				-- The list is shorter with a message under it.
				reveal(state, state.open :: number)
			end
			state.heard += 1
		elseif msg.file then
			held.files[`{msg.file.id}:{msg.file.place}`] = msg.file
			state.heard += 1
		elseif msg.msg == "find" then
			state.text = msg.value
		elseif msg.msg == "found" then
			state.finding = (msg.value or "") ~= "" or nil
			return state, move(state, 0)
		elseif msg.measured then
			state.width = math.floor(msg.width or state.width)
		elseif msg.move then
			return state, move(state, msg.move)
		elseif msg.step then
			step_year(state, msg.step)
		elseif msg.open then
			return state, open(state, msg.open)
		elseif msg.save then
			return state, file(state, "save", msg.save)
		elseif msg.show then
			return state, file(state, "show", msg.show)
		else
			for _, name in { "query", "year", "from", "has" } do
				if msg[name] then
					(state :: any)[name] = if (state :: any)[name] == msg[name] then nil else msg[name]
				end
			end
		end
		return state
	end,

	build = function(_: Props, state: State)
		local held = board(state)
		local title, message = found.without(held.mail)
		if title or held.mail.state == "loading" then
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				title and empty_state { icon = "mail-search", title = title, message = message },
			}
		end
		local row = state.open and held.by_id[state.open]
		local shown: any = nil
		if row then
			-- Its first line is known before msgvault answers.
			shown = held.open[row.id] or { id = row.id, subject = row.subject }
		end
		local view = { held = held, state = state, rows = found.shown(held, state), open = shown, width = state.width }
		return ui.column {
			grow = true,
			gap = "none",
			keys = KEYS,
			once = { "a", "c", "f", "o", "s", "x" },
			if held.mail.look == "console" then mail_console(view) else mail_comfortable(view),
			-- Only says how wide the window is; it draws nothing.
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
		}
	end,
}
