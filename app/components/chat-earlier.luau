-- The messages of a chat from before those its view keeps, read back a page at
-- a time: `chat_earlier {}` gives `agent-chat` the functions, and its list
-- draws the rows above the view's own. It asks the chat provider for the rows
-- before the first one (`{ earlier = key, chat }`).
--
-- The list builds only the rows near the screen, so any number may be read.
-- What is kept of them is bounded by the memory an instance has: past that,
-- those furthest from the end being read go, and a button brings them back.

type Page = { before: string, rows: { any }, weight: number }

type Held = {
	chat: string,
	-- The key of the first row the chat's view has, as it was last drawn.
	first: string,
	-- Oldest first; each ends where the next begins.
	pages: { Page },
	-- Where each page that went ended, the last one to go last.
	later: { string },
	-- What is on its way: the row before which, and which end it goes to.
	asked: { before: string, later: boolean }?,
	-- More came before the first page; nil until one arrived.
	more: boolean?,
	missing: boolean?,
	-- What went wrong, and at which end.
	error: { text: string, later: boolean }?,
	-- The rows of all pages that draw, nil once they changed.
	flat: { any }?,
	-- Those of them with diagrams.
	cards: { any }?,
}

-- What stands above the view's rows: elements, then rows (`cards` are those
-- with diagrams), then one between them and the view's.
type Above = { count: number, head: { any }, rows: { any }, cards: { any }, gap: any }

-- About how many bytes of rows stay as another page is asked for, of the
-- 8 MiB an instance may use: its memory is collected only once it has grown
-- to twice what is held, and a page arriving takes room of its own.
local MOST = 1_200_000

local chat_rows: any = use "chat-rows" {}

-- An instance draws one chat. What was read is not in its state, which is
-- saved as it changes and holds only so many values; it is asked for again.
local held: Held? = nil

local function of(chat: string): Held
	local now = held
	if now == nil or now.chat ~= chat then
		now = { chat = chat, first = "", pages = {}, later = {} } :: Held
		held = now
	end
	return now :: Held
end

-- About how many bytes `value` takes.
local function weigh(value: any): number
	if type(value) == "string" then
		return 24 + #value
	elseif type(value) ~= "table" then
		return 0
	end
	local weight = 64
	for _, item in value do
		weight += 40 + weigh(item)
	end
	return weight
end

local function page_of(before: string, rows: { any }): Page
	return { before = before, rows = rows, weight = weigh(rows) }
end

-- Lets go of pages from one end until the others fit; at least one stays. As
-- a page is asked for, not as it arrives: the list finds the row being read
-- by how many more rows there are.
local function fit(state: Held, oldest: boolean)
	local weight = 0
	for _, page in state.pages do
		weight += page.weight
	end
	while weight > MOST and #state.pages > 1 do
		local gone = table.remove(state.pages, if oldest then 1 else #state.pages) :: Page
		weight -= gone.weight
		if oldest then
			state.more, state.missing = true, nil
		else
			table.insert(state.later, gone.before)
		end
	end
end

-- Where in the conversation the row `key` names is.
local function place(key: string): number
	return tonumber(string.sub(key, 2)) or 0
end

-- Those of `rows` before the row `first`.
local function until_row(rows: { any }, first: string): { any }
	local older: { any } = {}
	for _, row in rows do
		if place(row.key) < place(first) then
			table.insert(older, row)
		end
	end
	return older
end

-- What was read of the rows before the view's first one. A view may have more
-- rows again than when they were read: those it has are its own to draw.
local function clip(state: Held): Held
	local first = state.first
	local newest = state.pages[#state.pages]
	local over = newest ~= nil and place(newest.before) > place(first)
	-- The first of these is the newest.
	if not over and (state.later[1] == nil or place(state.later[1]) <= place(first)) then
		return state
	end
	local clipped = table.clone(state)
	clipped.later, clipped.flat = {}, nil
	if newest and newest.before == first then
		return clipped
	elseif not over then
		-- What went ends where the view begins now.
		table.insert(clipped.later, first)
		for _, before in state.later do
			if place(before) < place(first) then
				table.insert(clipped.later, before)
			end
		end
		return clipped
	end
	clipped.pages = {}
	for _, page in state.pages do
		local rows = until_row(page.rows, first)
		if #rows > 0 then
			local before = if place(page.before) > place(first) then first else page.before
			table.insert(clipped.pages, { before = before, rows = rows, weight = page.weight })
		end
	end
	if #clipped.pages == 0 then
		clipped.more, clipped.missing = nil, nil
	end
	return clipped
end

-- Where the page of rows before the first one held ends.
local function oldest(state: Held): string
	local page = state.pages[1]
	return if page then page.rows[1].key else state.first
end

-- Where the rows between those held and the conversation below end; nil when
-- there are none.
local function gap(state: Held): string?
	local newest = state.pages[#state.pages]
	if newest == nil or newest.before == state.first then
		return nil
	end
	-- Pages that went come back one by one; past them, the conversation went
	-- on and let go of rows of its own.
	return state.later[#state.later] or state.first
end

-- The first of `rows` that goes after the pages held: the one where they
-- end, or the group of calls that spans it, which then replaces the part of
-- it they have. Nil when `rows` do not reach back to them.
local function joins(state: Held, rows: { any }): number?
	local newest = state.pages[#state.pages]
	if newest == nil then
		return 1
	end
	local from: number? = nil
	for index, row in rows do
		if place(row.key) > place(newest.before) then
			break
		end
		from = index
	end
	while from and newest and place(newest.rows[#newest.rows].key) >= place(rows[from].key) do
		table.remove(newest.rows)
		if #newest.rows == 0 then
			table.remove(state.pages)
			newest = state.pages[#state.pages]
		end
	end
	return from
end

-- Puts the page before `before`, newer than those held, after them. Answers
-- with the row before which to ask for more, when rows between are missing.
local function append(state: Held, before: string, rows: { any }): string?
	local newest = state.pages[#state.pages]
	if #rows == 0 then
		if newest then
			-- Nothing is left to read there: go on after it.
			newest.before = before
			state.error = { text = "The messages between were not kept", later = true }
		end
		if state.later[#state.later] == before then
			table.remove(state.later)
		end
		return nil
	end
	local from = joins(state, rows)
	if from == nil then
		if #state.later > 0 then
			-- A page that went may come back shorter, as the chat let go of
			-- rows meanwhile: the rest first, then this one again.
			table.insert(state.later, rows[1].key)
			return rows[1].key
		end
		-- Too much came between: this page is where to read from now.
		state.pages, state.more, state.missing = {}, true, nil
		from = 1
	end
	table.remove(state.later)
	table.insert(state.pages, page_of(before, table.move(rows, from :: number, #rows, 1, {})))
	return nil
end

-- What to ask the provider for the page before `before`, unless one is on
-- its way. The pages furthest from it go if there are too many.
local function ask(state: Held, before: string, later: boolean): { any }
	if state.asked then
		return {}
	end
	fit(state, later)
	state.flat = nil
	state.asked = { before = before, later = later }
	state.error = nil
	return { { earlier = before, chat = state.chat, id = { earlier = before, chat = state.chat } } }
end

-- Whether `msg` is a click on one of the buttons here, or a page.
local function hears(msg: any): boolean
	return type(msg) == "table" and (msg.read ~= nil or type(msg.reply) == "table" and msg.reply.earlier ~= nil)
end

-- What to send the provider, if anything, after a message that `hears`.
local function update(chat: string, msg: any): { any }
	local state = of(chat)
	if msg.read == "earlier" then
		return ask(state, oldest(state), false)
	elseif msg.read then
		local before = gap(state)
		return if before then ask(state, before, true) else {}
	end
	local asked = state.asked
	if asked == nil or msg.reply.chat ~= chat or asked.before ~= msg.reply.earlier then
		return {}
	end
	state.asked = nil
	if not msg.ok then
		state.error = { text = msg.error or "These messages could not be read", later = asked.later }
		return {}
	end
	state.flat = nil
	if not asked.later then
		if #msg.rows > 0 then
			table.insert(state.pages, 1, page_of(asked.before, msg.rows))
		end
		state.more, state.missing = msg.more, msg.missing
		return {}
	end
	local missing = gap(state)
	if missing == nil then
		-- The view has come to have all that was between.
		return {}
	end
	local rows = until_row(msg.rows, state.first)
	if #rows == 0 and #msg.rows > 0 then
		-- It has these, and not all of those before them.
		return ask(state, missing, true)
	end
	local before = if place(asked.before) > place(state.first) then state.first else asked.before
	local rest = append(state, before, rows)
	return if rest then ask(state, rest, true) else {}
end

local function line(element: any): any
	-- No key: the row under it is what stays in place as a page arrives.
	return ui.row { justify = "center", element }
end

local function button(label: string, end_: string, loading: boolean): any
	return line(ui.button { if loading then "Loading…" else label, small = true, variant = "ghost", msg = { read = end_ } })
end

local function said(state: Held, later: boolean): any
	local error = state.error
	return error and error.later == later and line(ui.text { error.text, size = "small", tone = "danger", wrap = true }) or nil
end

local function flat(state: Held): ({ any }, { any })
	local rows: { any }, cards: { any } = {}, {}
	for _, page in state.pages do
		for _, row in page.rows do
			if chat_rows.draws(row.type) then
				table.insert(rows, row)
			end
			if #(row.diagrams or {}) > 0 then
				table.insert(cards, row)
			end
		end
	end
	return rows, cards
end

-- What to draw above the rows of `chat`'s `view`.
local function above(chat: string, view: any): Above
	local state = of(chat)
	state.first = view.rows[1].key
	-- The view may have come to have some of them.
	state = clip(state)
	held = state
	local hidden = view.hidden or 0
	local more = state.more
	if more == nil then
		more = hidden > 0 or view.truncated == true
	end
	local head: { any } = {}
	if more then
		local label = if state.more == nil and hidden > 0 then `Show earlier ({hidden})` else "Show earlier"
		table.insert(head, button(label, "earlier", state.asked ~= nil and not state.asked.later))
	elseif state.missing then
		table.insert(head, line(ui.text { "Earlier messages were not kept", size = "small", tone = "muted" }))
	end
	local failed = said(state, false)
	if failed then
		table.insert(head, failed)
	end
	if state.flat == nil then
		state.flat, state.cards = flat(state)
	end
	local rows, cards = state.flat :: { any }, state.cards :: { any }
	local between: any = nil
	if gap(state) then
		between = ui.column {
			gap = "small",
			said(state, true),
			button("Show the messages between", "later", state.asked ~= nil and state.asked.later),
		}
	else
		between = said(state, true)
	end
	return { count = #head + #rows, head = head, rows = rows, cards = cards, gap = between }
end

-- Above a view that stands in for a chat's, none of which can be read.
local function unread(view: any?): Above
	local hidden = view and view.hidden or 0
	local head = if hidden > 0 then { line(ui.text { `{hidden} earlier rows are not kept`, size = "small", tone = "muted" }) } else {}
	return { count = #head, head = head, rows = {}, cards = {} }
end

-- The `index`th of what is above: an element, or a row.
local function at(all: Above, index: number): (any, any)
	return all.head[index], all.rows[index - #all.head]
end

local all = {
	above = above,
	at = at,
	hears = hears,
	unread = unread,
	update = update,
}

return component {
	title = "Chat Earlier",
	category = "Data",
	icon = "history",
	description = "The functions that read a long chat back past the rows its view keeps, a page at a time, and say what stands above them; it draws nothing.",
	when = "Inside `agent-chat` only, or a transcript of your own look in an instance of its own.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Reads a conversation back", tone = "muted" } else all
	end,
}
