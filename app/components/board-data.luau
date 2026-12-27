-- What a view of a shared board holds: `board_data {}` gives the functions.
-- The `boards` provider (crates/moonframe-boards) sends the board once, then
-- each change to it. What the user does shows at once, before the provider
-- answers: those changes are kept apart, over the board as it was last told,
-- and go as the board brings them back, or as they are refused. A view keeps
-- it in a table of its file, never in its state, which is saved to disk.

local talk: any = use "board-threads" {}

export type Item = { id: string, kind: string, order: string, by: string?, fields: { [string]: any } }
export type Op = { op: string, id: string, kind: string?, fields: { [string]: any }?, after: string? }
export type Pending = { id: string, ops: { Op }, revision: number? }
export type Held = {
	-- The board as it was last told.
	revision: number,
	items: { [string]: Item },
	-- What is said about them, by number, and the chat whose window this is.
	threads: { [number]: any },
	chat: string?,
	-- This view's number, which no other has.
	view: number,
	-- What the user did that the board does not have yet; `revision` once the
	-- provider said which one has it.
	pending: { Pending },
	-- Numbers the changes sent.
	count: number,
	-- What `pages` answered last, until anything changes.
	pages: { any }?,
	there: { [string]: Item }?,
	-- A page has more than can be drawn, so `pages` left some out.
	full: boolean?,
	-- Operations of the gesture under way.
	queue: { Op },
}
-- What the view's state says of its board, which is saved.
export type View = {
	-- The one on show, and where it is held in `boards`.
	board: string?,
	held: string?,
	-- "loading", "asking", "ready", "refused" or "unavailable".
	status: string?,
	-- What to say of it.
	problem: string?,
	-- Counts what was told, as only a new state is drawn.
	heard: number?,
	-- In a copy of a chat someone sent: its board as it was then, as text
	-- (crates/moonframe-boards/src/copied.rs). `taken` once it was shown.
	sent: { board: string, items: string, taken: boolean? }?,
}

-- Operations the provider takes as one change (crates/moonframe-boards), and
-- values one message holds, with some room for the rest of it: the most a
-- page may have, too, to be drawn.
local MOST_OPS = 900
local MOST_VALUES = 9500

-- The boards on show, by board and view.
local boards: { [string]: Held } = {}

local function new(view: number): Held
	return { revision = 0, items = {}, threads = {}, view = view, pending = {}, count = 0, queue = {} }
end

local function changed(held: Held)
	held.pages, held.there = nil, nil
end

-- Drops what the board has by now.
local function settle(held: Held)
	local left = {}
	for _, change in held.pending do
		if not (change.revision and change.revision <= held.revision) then
			table.insert(left, change)
		end
	end
	held.pending = left
end

-- Takes in what the provider told of the board; what is older than what is
-- here says nothing new.
local function hear(held: Held, board: any)
	if board.revision < held.revision then
		return
	end
	for _, item in board.items or {} do
		held.items[item.id] = item
	end
	for _, id in board.removed or {} do
		held.items[id] = nil
	end
	talk.hear(held.threads, board)
	held.revision = board.revision
	settle(held)
	changed(held)
end

-- What became of a change: whether it was refused.
local function answered(held: Held, answer: any): boolean
	for index, change in held.pending do
		if change.id == answer.id then
			change.revision = answer.revision
			if answer.error then
				table.remove(held.pending, index)
			end
			break
		end
	end
	settle(held)
	changed(held)
	return answer.error ~= nil
end

-- The items as the user left them.
local function there(held: Held): { [string]: Item }
	if held.there then
		return held.there
	end
	local items = table.clone(held.items)
	local function apply(op: Op, order: number)
		local item = items[op.id]
		if op.op == "put" then
			items[op.id] = {
				id = op.id,
				kind = op.kind :: string,
				-- After all the board has.
				order = if item then item.order else string.format("~%06d", order),
				fields = op.fields or {},
			}
		elseif op.op == "remove" then
			items[op.id] = nil
		elseif op.op == "set" and item then
			local fields = table.clone(item.fields)
			for name, value in op.fields or {} do
				fields[name] = value
			end
			local set = table.clone(item)
			set.fields = fields
			items[op.id] = set
		end
	end
	local order = 0
	for _, change in held.pending do
		for _, op in change.ops do
			order += 1
			apply(op, order)
		end
	end
	for _, op in held.queue do
		order += 1
		apply(op, order)
	end
	held.there = items
	return items
end

-- The id the layer a page seems to have, while it has none, is put on the
-- board with: the page's own, as an id is of one item on the whole board.
local function base_of(items: { [string]: Item }, page: string): string
	local stem = `{string.sub(page, 1, 50)}-base`
	local id, count = stem, 1
	while items[id] do
		count += 1
		id = `{stem}{count}`
	end
	return id
end

-- A diagram's items as the pages `diagram-board` draws.
local function pages(held: Held): { any }
	if held.pages then
		return held.pages
	end
	local all = there(held)
	local items: { Item } = {}
	for _, item in all do
		table.insert(items, item)
	end
	table.sort(items, function(a: Item, b: Item)
		if a.order == b.order then
			return a.id < b.id
		end
		return a.order < b.order
	end)
	local out: { any } = {}
	local by_id: { [string]: any } = {}
	local values: { [string]: number } = {}
	held.full = false
	for _, item in items do
		if item.kind == "page" then
			local page = { id = item.id, title = item.fields.title, shapes = {}, links = {}, layers = {}, base = base_of(all, item.id) }
			by_id[item.id] = page
			table.insert(out, page)
		end
	end
	local lists: { [string]: string } = { shape = "shapes", link = "links", layer = "layers" }
	for _, item in items do
		local page = by_id[item.fields.page]
		local list = lists[item.kind]
		local fits = true
		if page and item.kind ~= "layer" then
			-- As the provider counts them (crates/moonframe-boards/src/diagram.rs).
			local count = (values[page.id] or 0) + 2
			for _ in item.fields do
				count += 1
			end
			fits = count <= MOST_VALUES
			if fits then
				values[page.id] = count
			else
				held.full = true
			end
		end
		if page and list and fits then
			local drawn = table.clone(item.fields)
			drawn.page = nil
			drawn.id = item.id
			table.insert(page[list], drawn)
		end
	end
	held.pages = out
	return out
end

local function queue(held: Held, op: Op)
	table.insert(held.queue, op)
	changed(held)
end

-- Makes sure `page` is on the board: an empty one shows a page all the same.
local function need_page(held: Held, page: any)
	if not there(held)[page.id] then
		queue(held, { op = "put", id = page.id, kind = "page", fields = { title = page.title or page.id } })
	end
end

local function title(held: Held, page: any, layer: any, text: string)
	need_page(held, page)
	local id = if layer then layer.id else page.id
	if there(held)[id] then
		queue(held, { op = "set", id = id, fields = { title = text } })
	else
		queue(held, { op = "put", id = id, kind = "layer", fields = { page = page.id, title = text } })
	end
end

-- Adds a layer over those the page shows, which may be one it does not have.
local function add_layer(held: Held, page: any, shown: { any }, id: string, text: string)
	need_page(held, page)
	for _, layer in shown do
		if not there(held)[layer.id] then
			title(held, page, layer, layer.title or layer.id)
		end
	end
	title(held, page, { id = id }, text)
end

-- What a gesture on `page` changed, as `diagram-board` records it by id: made,
-- some fields set, or gone.
local function write(held: Held, page: any, records: { [string]: any })
	need_page(held, page)
	local ids: { string } = {}
	for id in records do
		table.insert(ids, id)
	end
	-- In the order they were made; a link after the shapes it is between.
	local function rank(id: string): number
		local record = records[id]
		return if record and record.made then (record.n or 0) + (if record.link then 1e9 else 0) else -1
	end
	table.sort(ids, function(a: string, b: string)
		local one, two = rank(a), rank(b)
		return if one == two then a < b else one < two
	end)
	for _, id in ids do
		local record = records[id]
		if record and (record.made or record.set) then
			local fields: { [string]: any } = {}
			for name, value in record.made or {} do
				fields[name] = value
			end
			for name, change in record.set or {} do
				fields[name] = change.value
			end
			fields.id = nil
			-- Not the layer a page without any seems to have, nor another page's.
			local layer = fields.layer and there(held)[fields.layer]
			if not (layer and layer.kind == "layer" and layer.fields.page == page.id) then
				fields.layer = nil
			end
			if record.made then
				fields.page = page.id
				queue(held, { op = "put", id = id, kind = if record.link then "link" else "shape", fields = fields })
			elseif next(fields) ~= nil then
				queue(held, { op = "set", id = id, fields = fields })
			end
		else
			queue(held, { op = "remove", id = id })
		end
	end
end

local function fresh(held: Held): string
	held.count += 1
	return `{held.view}-{held.count}`
end

-- Whether a gesture is more than one change takes: it is done whole or not at
-- all, so that one undo takes all of it back.
local function too_much(ops: { Op }): boolean
	local values = 0
	for _, op in ops do
		values += 6
		for _ in op.fields or {} do
			values += 1
		end
	end
	return #ops > MOST_OPS or values > MOST_VALUES
end

-- What to tell the provider of the gesture: nothing, or one change.
local function flush(held: Held): { any }
	if #held.queue == 0 then
		return {}
	end
	local change: Pending = { id = fresh(held), ops = held.queue }
	table.insert(held.pending, change)
	held.queue = {}
	return { { to = "provider:boards", msg = { change = { id = change.id, ops = change.ops, seen = held.revision } } } }
end

-- A view -------------------------------------------------------------------

local function ask(msg: any): any
	return { to = "provider:boards", msg = msg }
end

local function held_of(state: View): Held?
	return state.held and boards[state.held]
end

-- A field's text, as it was before `copied.rs` wrote it.
local function unescaped(text: string): string
	return (string.gsub(text, "%%(%x%x)", function(code: string)
		return string.char(tonumber(code, 16) :: number)
	end))
end

-- The items of a board that came with a copy, read once.
local function read_sent(text: string): Held
	local held = new(0)
	local order = 0
	for line in string.gmatch(text, "[^\n]+") do
		local parts = string.split(line, "\t")
		if #parts >= 2 then
			order += 1
			local item: Item = { id = unescaped(parts[2]), kind = unescaped(parts[1]), order = string.format("%06d", order), fields = {} }
			for index = 3, #parts do
				local name, kind, value = string.match(parts[index], "^([^=]+)=(%l)(.*)$")
				if name and value then
					item.fields[unescaped(name)] = if kind == "n" then tonumber(value) elseif kind == "b" then value == "true" else unescaped(value)
				end
			end
			held.items[item.id] = item
		end
	end
	return held
end

-- The last such boards drawn, by their text.
local sent_boards: { { text: string, held: Held } } = {}

-- `props` with the pages of the board a copy came with: nobody else's, so the
-- user changes them as pages a parent gives.
local function sent(props: any, state: View): any
	local came = state.sent
	if not came or came.board ~= props.board then
		return nil
	end
	for _, known in sent_boards do
		if known.text == came.items then
			return { id = props.id, pages = pages(known.held) }
		end
	end
	local held = read_sent(came.items)
	table.insert(sent_boards, 1, { text = came.items, held = held })
	sent_boards[5] = nil
	return { id = props.id, pages = pages(held) }
end

-- The first time, what its sender had under way is not the reader's.
local function take_sent(state: any)
	if state.sent and not state.sent.taken then
		for _, field in { "records", "pages", "layers", "names", "hidden", "undo", "redo", "selected", "keeping" } do
			state[field] = {}
		end
		state.sent = { board = state.sent.board, items = state.sent.items, taken = true }
		state.held, state.status, state.problem = nil, nil, nil
	end
end

-- `props` with the board's pages, once it is here.
local function with(props: any, state: View): (any, Held?)
	local held = props.board and props.board == state.board and held_of(state)
	if not held then
		return props, nil
	end
	return { id = props.id, board = props.board, pages = pages(held) }, held
end

local function drop(state: View)
	if state.held then
		boards[state.held] = nil
	end
	state.held = nil
end

local function leave(state: View): { any }
	drop(state)
	return { ask { leave = true } }
end

-- What the user did on a board is not of the pages the parent gives now: the
-- view starts over, and the provider hears it left.
local function apart(state: any, props: any): { any }
	if not state.board and not state.held then
		return {}
	end
	for _, field in { "records", "pages", "layers", "names", "hidden", "active", "undo", "redo", "selected", "keeping", "seen" } do
		state[field] = {}
	end
	for _, page in props.pages or {} do
		state.seen[page.id] = true
	end
	state.page, state.naming = nil, nil
	state.board, state.status, state.problem = nil, nil, nil
	return leave(state)
end

-- Whether `msg` is of a board, which may come after the view left it.
local function of_board(msg: any): boolean
	return type(msg) == "table" and (msg.board or msg.changed or msg.follow) ~= nil
end

-- Asks for the board anew. What the user did on another, or on pages, is not
-- of it.
local function watch(state: any, props: any): { any }
	drop(state)
	state.talk = nil
	if state.board ~= props.board then
		state.board = props.board
		for _, field in { "records", "pages", "layers", "names", "hidden", "undo", "redo", "selected" } do
			state[field] = {}
		end
	end
	state.status, state.problem = "loading", nil
	return { ask { watch = props.board } }
end

local function told(state: any, board: any)
	if board.id and board.id ~= state.board then
		-- Of one it showed before.
		return
	end
	state.heard = (state.heard or 0) + 1
	state.status = board.state
	if board.state ~= "ready" then
		state.problem = board.error
		return
	elseif board.since == nil then
		local known = held_of(state)
		if board.view then
			-- All of it: another view from now on, as the provider counts them.
			drop(state)
			state.held = `{board.id}:{board.view}`
			boards[state.held] = new(board.view)
			boards[state.held].chat = board.chat
			state.problem = nil
		elseif known then
			-- All of it again, as too much changed at once to tell: what the
			-- user did, and the numbers of this view, stay.
			known.items, known.threads, known.revision = {}, {}, 0
		end
	end
	local held = held_of(state)
	if held then
		hear(held, board)
		-- A tab another chat adds waits for the user to open it.
		for _, page in pages(held) do
			state.seen[page.id] = true
		end
		-- What others drew comes into view, where the user has not moved.
		for _, item in if board.since then board.items or {} else {} do
			if item.by ~= "you" then
				state.others = (state.others or 0) + 1
				for _, page in pages(held) do
					state.keeping[page.id] = true
				end
				break
			end
		end
	end
end

-- Why a change was refused, for the user.
local function why(problem: string): string
	if string.find(problem, "Nothing was done", 1, true) then
		return "Someone else had just changed that, so theirs stays."
	end
	local plain = string.gsub(problem, "`", "")
	return string.upper(string.sub(plain, 1, 1)) .. string.sub(plain, 2) .. "."
end

-- What a view of a board hears; `step` does what the user did, and queues it.
local function update(state: any, msg: any, props: any, step: (any, any, any, Held?) -> { any }): { any }
	if type(msg) == "table" and msg.board then
		told(state, msg.board)
		return {}
	elseif msg == "watch" or state.board ~= props.board then
		return watch(state, props)
	elseif type(msg) == "table" and msg.follow then
		-- It is asked for already.
		return {}
	end
	local drawn, held = with(props, state)
	if not held then
		return {}
	elseif type(msg) == "table" and msg.changed then
		state.heard = (state.heard or 0) + 1
		if answered(held, msg.changed) then
			state.problem = why(msg.changed.error)
		end
		return {}
	end
	local answer = talk.update(state, msg, held.threads, function(): string
		return fresh(held)
	end)
	if answer then
		local noted = type(msg) == "table" and msg.noted
		if noted and noted.error then
			state.problem = why(noted.error)
		end
		return answer
	end
	state.problem = nil
	if msg == "undo" or msg == "redo" then
		state.selected = {}
		return { ask { [msg] = fresh(held) } }
	end
	local sends = step(state, msg, drawn, held)
	if #held.queue == 0 then
		return sends
	end
	local problem: string? = nil
	if too_much(held.queue) then
		problem = "That changes too much at once. Select fewer shapes."
	else
		pages(held)
		problem = if held.full then "This page is full. Put more on another page." else nil
	end
	if problem then
		held.queue = {}
		changed(held)
		state.problem = problem
		return sends
	end
	for _, send in flush(held) do
		table.insert(sends, send)
	end
	return sends
end

-- What is said about the shapes of the page on show, to draw: `board-threads`
-- says what of it there is.
local function threads(props: any, state: any, held: Held?, page: any, shapes: { any }, native: boolean): any
	return if held then talk.view(props.id, state, held.threads, held.chat, page.id, shapes, native, function(id: string): boolean
		return there(held)[id] ~= nil
	end) else {}
end

local WAITS: { [string]: string } = {
	loading = "Opening the board…",
	asking = "Another chat made this board. Say in the chat whether this one may use it.",
	refused = "This chat may not use the board.",
}

-- What shows until there is a board.
local function waiting(state: View, app: any): any
	if not (app and app.boards) then
		-- A copy of a chat someone sent, or an app without the provider.
		return ui.column { padding = "large", ui.text { "This diagram is on a board of the app it was made in, which isn't here.", tone = "muted", wrap = true } }
	end
	local status = state.status or "loading"
	local again = status == "refused" or status == "unavailable"
	return ui.column {
		padding = "large",
		gap = "small",
		align = "start",
		ui.text { WAITS[status] or (state.problem and why(state.problem)) or "The board can't be shown.", tone = "muted", wrap = true },
		again and ui.button { "Try again", msg = "watch", variant = "outline", small = true },
	}
end

local all = {
	apart = apart,
	of_board = of_board,
	held = held_of,
	with = with,
	sent = sent,
	take_sent = take_sent,
	watch = watch,
	leave = leave,
	update = update,
	threads = threads,
	waiting = waiting,
	title = title,
	add_layer = add_layer,
	write = write,
	queue = queue,
}

return component {
	title = "Board Data",
	category = "Data",
	icon = "workflow",
	description = "The functions that hold a shared board for `diagram-board`, and what the user did on it until the board has it; it draws nothing.",
	when = "Inside `diagram-board` only, or a view of your own of a board.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Holds a shared board", tone = "muted" } else all
	end,
}
