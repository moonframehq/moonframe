-- What is said about the shapes of a shared board: `board_threads {}` gives the
-- functions. Agents say it, in threads the `boards` provider keeps beside the
-- shapes. `diagram-board` shows a numbered pin on each shape one is about, the
-- open one as a card beside them, and all of them in a list; the user answers
-- there, and an agent reads it the next time it uses the board.

local icon_button = use "icon-button"

type Said = { by: string, text: string }
export type Thread = {
	thread: number,
	page: string,
	about: { string },
	title: string,
	-- "open", "yours", "answered" or "settled".
	state: string,
	said: { Said },
	choices: { string },
}
-- Threads by number.
export type Threads = { [number]: Thread }
-- What the user looks at, kept in the board's state as `talk`.
type Talk = {
	-- The thread whose card shows.
	open: number?,
	-- Counts what was opened, as the canvas tells of each time once.
	opened: number?,
	list: boolean?,
	-- Where its shapes are, as `ui.diagram` tells; nil while they move.
	spots: any?,
	-- The answer the provider has not taken yet.
	sending: string?,
	-- The app asks the user whether it is theirs.
	asking: boolean?,
	-- How many were taken: the field starts empty after each.
	sent: number?,
}

local WIDTH, NEAR, EDGE = 300, 12, 8
-- A pin stands out over the top of its shape.
local PIN = 16
-- Out of the window, so that the field keeps what is being written in it.
local AWAY = -10000
-- Room enough under the shapes for what is said, the choices and the field.
local ENOUGH = 380

local STATES: { [string]: { word: string, tone: string, rank: number } } = {
	yours = { word = "For you", tone = "warning", rank = 1 },
	open = { word = "Under discussion", tone = "accent", rank = 2 },
	answered = { word = "Answered", tone = "success", rank = 3 },
	settled = { word = "Settled", tone = "muted", rank = 4 },
}

local function look(thread: Thread): { word: string, tone: string, rank: number }
	return STATES[thread.state] or STATES.open
end

local function talk_of(state: any): Talk
	if type(state.talk) ~= "table" then
		state.talk = {}
	end
	return state.talk
end

-- Takes in the threads the provider told: those that changed, and the numbers
-- of all there are.
local function hear(threads: Threads, board: any)
	for _, thread in board.threads or {} do
		threads[thread.thread] = thread
	end
	if board.all_threads then
		local kept: { [number]: boolean } = {}
		for _, number in board.all_threads do
			kept[number] = true
		end
		for number in threads do
			if not kept[number] then
				threads[number] = nil
			end
		end
	end
end

-- What needs the user first, then the newest.
local function sorted(threads: Threads): { Thread }
	local out: { Thread } = {}
	for _, thread in threads do
		table.insert(out, thread)
	end
	table.sort(out, function(a: Thread, b: Thread)
		local one, two = look(a).rank, look(b).rank
		return if one == two then a.thread > b.thread else one < two
	end)
	return out
end

local function show(state: any, thread: Thread?)
	local talk = talk_of(state)
	talk.open = thread and thread.thread
	talk.opened = (talk.opened or 0) + 1
	talk.spots, talk.list = nil, nil
	if thread and state.page ~= thread.page then
		state.page = thread.page
		state.selected = {}
	end
end

-- What `msg` does to the threads: what to send, or nil when it is not about
-- them. `fresh` names an answer.
local function update(state: any, msg: any, threads: Threads, fresh: () -> string): { any }?
	local talk = talk_of(state)
	local function answer(note: any): { any }
		if talk.sending then
			return {}
		end
		talk.sending = fresh()
		note.id = talk.sending
		return { { to = "provider:boards", msg = { note = note } } }
	end
	if msg == "threads" then
		talk.list = not talk.list
		return {}
	elseif msg == "close-threads" then
		talk.list = nil
		return {}
	elseif msg == "close-thread" then
		show(state, nil)
		return {}
	elseif type(msg) ~= "table" then
		return nil
	elseif msg.thread then
		show(state, threads[msg.thread])
		return {}
	elseif msg.pin then
		local number = tonumber(msg.pin)
		show(state, if number and number ~= talk.open then threads[number] else nil)
		return {}
	elseif msg.spots then
		if tonumber(msg.spots.id) == talk.open then
			talk.spots = if msg.spots.w then msg.spots else nil
		end
		return {}
	elseif msg.say then
		local text = string.match(msg.text or msg.value or "", "^%s*(.-)%s*$") or ""
		return if text == "" then {} else answer { thread = msg.say, text = text }
	elseif msg.settle then
		return answer { thread = msg.settle, settle = true }
	elseif msg.noted then
		if msg.noted.id == talk.sending and msg.noted.asking then
			talk.asking = true
		elseif msg.noted.id == talk.sending then
			talk.sending, talk.asking = nil, nil
			if not msg.noted.error then
				talk.sent = (talk.sent or 0) + 1
			end
		end
		return {}
	end
	return nil
end

-- What the user said, or picked in the window of `chat`.
local function is_users(by: string, chat: string?): boolean
	return by == "you" or (chat ~= nil and by == `{chat}~window`)
end

-- Who wrote each of `said`, for the user of `chat`: the agents of other chats
-- are told apart by a number when there are several.
local function names(said: { Said }, chat: string?): { string }
	local others: { [string]: number } = {}
	local count = 0
	for _, one in said do
		local from = string.match(one.by, "^[^~]*") or one.by
		if not is_users(one.by, chat) and from ~= chat and not others[from] then
			count += 1
			others[from] = count
		end
	end
	local out: { string } = {}
	for _, one in said do
		local from = string.match(one.by, "^[^~]*") or one.by
		local role = if string.find(one.by, "~helper-", 1, true) then "helper" elseif string.find(one.by, "~window$") then "window" else "agent"
		if is_users(one.by, chat) then
			table.insert(out, "You")
		elseif from == chat then
			table.insert(out, `This chat's {role}`)
		else
			table.insert(out, `Another chat's {role}{if count > 1 then ` {others[from]}` else ""}`)
		end
	end
	return out
end

local function number(thread: Thread): any
	return ui.row {
		class = `board-thread-number board-thread-{thread.state}`,
		width = 20,
		height = 20,
		shrink = false,
		align = "center",
		justify = "center",
		ui.text { tostring(thread.thread), size = "small", weight = "semibold" },
	}
end

local function clamp(value: number, least: number, most: number): number
	return math.max(least, math.min(value, most))
end

-- Where the card goes, and how tall it may be: under the shapes, else over
-- them, else beside them, and never on them while there is room.
local function place(spots: any?): (any, number?)
	if not spots then
		return { top = 0, left = AWAY }, nil
	end
	local width, height = spots.width, spots.height
	local right, bottom = spots.x + spots.w, spots.y + spots.h
	if right < 0 or bottom < 0 or spots.x > width or spots.y > height then
		return { top = 0, left = AWAY }, nil
	end
	local below, above = height - bottom - NEAR - EDGE, spots.y - PIN - EDGE
	local left = clamp((spots.x + right - WIDTH) / 2, EDGE, math.max(EDGE, width - WIDTH - EDGE))
	if below < 220 and above < 220 then
		local beside = if width - right >= WIDTH + NEAR + EDGE then right + NEAR elseif spots.x >= WIDTH + NEAR + EDGE then spots.x - NEAR - WIDTH else nil
		if beside then
			return { top = EDGE, left = beside }, height - 2 * EDGE
		end
	end
	if below >= ENOUGH or below >= above then
		return { top = bottom + NEAR, left = left }, math.max(below, 80)
	end
	return { bottom = height - spots.y + PIN, left = left }, math.max(above, 80)
end

local function card(id: string, talk: Talk, thread: Thread, chat: string?, drawn: boolean): any
	local float: any, tall: number? = { top = EDGE, right = EDGE }, 420
	if drawn then
		float, tall = place(talk.spots)
	end
	local rows: { any } = {}
	local who = names(thread.said, chat)
	for index, one in thread.said do
		table.insert(
			rows,
			ui.column {
				gap = "none",
				ui.text { who[index], size = "small", weight = "medium" },
				ui.text { one.text, size = "small", tone = if is_users(one.by, chat) then nil else "muted", wrap = true },
			}
		)
	end
	local waits = talk.sending ~= nil
	local choices: { any } = {}
	if #thread.choices > 0 then
		for _, choice in thread.choices do
			table.insert(choices, ui.button { choice, msg = { say = thread.thread, text = choice }, variant = "outline", small = true, disabled = waits })
		end
	end
	return ui.column {
		class = "board-thread",
		float = float,
		width = WIDTH,
		max_height = tall,
		gap = "none",
		ui.row {
			class = "board-thread-title",
			align = "center",
			shrink = false,
			number(thread),
			ui.column {
				grow = true,
				gap = "none",
				ui.text { thread.title, weight = "semibold", wrap = true },
				ui.text { look(thread).word, size = "small", tone = "muted" },
			},
			icon_button { icon = "x", tooltip = "Close", msg = "close-thread", size = "small" },
		},
		ui.column {
			class = "board-thread-said",
			scroll = true,
			shrink = true,
			-- The last word is what an answer is to.
			scroll_end = #thread.said,
			table.unpack(rows),
		},
		#choices > 0 and ui.row { class = "board-thread-choices", shrink = false, wrap = true, gap = "small", table.unpack(choices) },
		(talk.asking or thread.state == "answered") and ui.row {
			class = "board-thread-hint",
			shrink = false,
			ui.text { if talk.asking then "Agents of other chats act on this, so the app asks you to confirm it." else "Agents read this when they next use the board. To have one act now, tell it in its chat.", size = "small", tone = "muted", wrap = true },
		},
		thread.state ~= "settled" and ui.row {
			class = "board-thread-answer",
			align = "center",
			shrink = false,
			ui.input {
				id = `{id}-thread-{thread.thread}-{talk.sent or 0}`,
				placeholder = if thread.state == "yours" then "Answer in your words" else "Reply",
				submit = { say = thread.thread },
				keys = { escape = "close-thread" },
				grow = true,
			},
			ui.button { "Settle", msg = { settle = thread.thread }, variant = "ghost", small = true, disabled = waits, tooltip = "End this thread: its pins go" },
		},
	}
end

-- The toolbar's button and the list it opens; nil while nothing was said.
local function button(state: any, threads: Threads): any
	local all = sorted(threads)
	if #all == 0 then
		return nil
	end
	local talk = talk_of(state)
	local yours, going = 0, 0
	local rows: { any } = {}
	for _, thread in all do
		yours += if thread.state == "yours" then 1 else 0
		going += if thread.state ~= "settled" then 1 else 0
		table.insert(
			rows,
			ui.row {
				class = "board-threads-row",
				align = "center",
				msg = { thread = thread.thread },
				selected = thread.thread == talk.open,
				number(thread),
				ui.row { grow = true, ui.text { thread.title, truncate = true, tone = if thread.state == "settled" then "muted" else nil } },
				ui.text { look(thread).word, size = "small", tone = "muted" },
			}
		)
	end
	local label = if yours > 0 then `Threads: {yours} for you` elseif going > 0 then `Threads: {going}` else "Threads"
	return ui.popover {
		open = talk.list == true,
		dismiss = "close-threads",
		side = "bottom",
		align = "end",
		width = 320,
		content = ui.column { class = "board-threads", max_height = 360, scroll = true, table.unpack(rows) },
		ui.button { label, icon = "messages-square", msg = "threads", variant = if yours > 0 then "outline" else "ghost", small = true },
	}
end

-- What the board draws of them while `page` shows these `shapes`: `pins`, the
-- one `pinned` with its `seq` and its shapes to `highlight` for the canvas, the `card` over
-- it, and the `button`. `native` when the canvas draws pins.
local function view(id: string, state: any, threads: Threads, chat: string?, page: string, shapes: { any }, native: boolean, has: (string) -> boolean): any
	local out: any = { button = button(state, threads) }
	if not out.button then
		return out
	end
	local there: { [string]: boolean } = {}
	for _, shape in shapes do
		there[shape.id] = true
	end
	local function drawn(thread: Thread): boolean
		for _, about in thread.about do
			if there[about] then
				return native
			end
		end
		return false
	end
	local talk = talk_of(state)
	local open = talk.open and threads[talk.open]
	-- One whose page is gone is read on whichever shows.
	if open and (open.page == page or not has(open.page)) then
		local seen = drawn(open)
		out.card = card(id, talk, open, chat, seen)
		if seen then
			out.pinned, out.seq = tostring(open.thread), talk.opened
			out.highlight = open.about
		end
	end
	out.pins = {}
	for _, thread in threads do
		-- A settled one shows while it is open, to say what it was about.
		if thread.page == page and (thread.state ~= "settled" or thread == open) then
			table.insert(out.pins, { id = tostring(thread.thread), tone = look(thread).tone, about = thread.about })
		end
	end
	table.sort(out.pins, function(a: any, b: any)
		return (tonumber(a.id) or 0) < (tonumber(b.id) or 0)
	end)
	return out
end

local all = { hear = hear, update = update, view = view }

local EXAMPLE: Thread = {
	thread = 1,
	page = "p",
	about = { "pack" },
	title = "Pack before or after the check?",
	state = "yours",
	said = {
		{ by = "app/window-1~main-agent", text = "The fraud check can take an hour." },
		{ by = "app/window-2~main-agent", text = "Then an order may be packed and refused." },
	},
	choices = { "Hold packing", "Pack right away" },
}

return component {
	title = "Board Threads",
	category = "Data",
	icon = "messages-square",
	description = "The functions that show what agents say about the shapes of a shared board, as pins, a card and a list, and take the user's answers.",
	when = "Inside `diagram-board` only, or a view of your own of a board.",
	props = {},
	styles = {
		[".board-thread"] = { background = "background", border = "all", border_color = "border", radius = 12, shadow = "0 8px 24px #00000033" },
		[".board-thread-title"] = { padding = { 12, 10, 8, 12 }, gap = 8 },
		[".board-thread-said"] = { padding = { 0, 12, 10, 12 }, gap = 10 },
		[".board-thread-choices"] = { padding = { 0, 12, 10, 12 } },
		[".board-thread-hint"] = { padding = { 0, 12, 10, 12 } },
		[".board-thread-answer"] = { padding = { 8, 10 }, gap = 6, border = "top", border_color = "border" },
		[".board-thread-number"] = { radius = 999, background = "accent", color = "accent-foreground" },
		[".board-thread-yours"] = { background = "warning", color = "#1c1917" },
		[".board-thread-answered"] = { background = "success", color = "#1c1917" },
		[".board-thread-settled"] = { background = "muted-foreground", color = "background" },
		[".board-threads"] = { padding = 6, gap = 2 },
		[".board-threads-row"] = { padding = { 6, 8 }, radius = 6, gap = 8 },
		[".board-threads-row:hover"] = { background = "list-hover" },
		[".board-threads-row:selected"] = { background = "accent/15" },
	},
	example = { shows = true },

	build = function(props: any): any
		if not props.shows then
			return all
		end
		return ui.row { width = WIDTH + 2 * EDGE, height = 270, card("example", {}, EXAMPLE, "app/window-1", false) }
	end,
}
