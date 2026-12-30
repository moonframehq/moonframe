-- What the chats' agents show the user over whatever they are looking at:
-- toasts, questions and cards of their own (components/agent-popups draws
-- them). The shell gives each chat these tools and hands the calls here.
--
-- Who called is `by`, which the app adds from the chat's pass: never the
-- agent's word. An answer goes to that chat as the user's next message, and
-- says it came from a popup, as an agent wrote its words.
--
-- `popup_desk { data = true }` gives the functions; each takes the shell's
-- state, whose `popups` they keep.

type Choice = { label: string, text: string?, note: string? }
type Popup = {
	n: number,
	-- The `n` of the first in its place, which it is drawn under.
	seat: number?,
	by: string,
	key: string,
	kind: string, -- `toast`, `question`, `card` or `muted`, which is Simple's own
	level: string?,
	title: string,
	text: string?,
	progress: number?,
	choices: { Choice }?,
	picked: number?,
	source: string?,
	centered: boolean?,
	later: boolean?, -- put off: a toast until its chat is opened again
	sending: boolean?, -- answered, and out of sight until the chat has it
}
type Desk = { list: { Popup }, muted: { [string]: boolean }, last: number }

-- The most kept, of one chat and of all, and how long a passing one stays.
local MOST_OF_ONE, MOST = 5, 20
local SECONDS = 8
local MAX_TITLE, MAX_TEXT, MAX_LABEL, MAX_KEY = 120, 400, 60, 40
local MAX_SOURCE = 32 * 1024
local MAX_SAID = 1000
local CHOICES = 5
local LEVELS = { info = true, done = true, warning = true, working = true }
local TIMER = "popup-"
local SENT = "popup-sent:"

local ID = { about = "A short name. The same one again changes the popup in place", optional = true }

local TOOLS: { AgentTool } = {
	{
		name = "show_toast",
		about = "Show the user a small note in the corner, over whichever chat they are in: work that finished while they were elsewhere, a long job's progress, or trouble. Not for each step, and not for what your answer says anyway. One that is finished or only informs goes by itself, so say it in the chat too.",
		takes = {
			title = "What happened, in a few words",
			text = { about = "One more line", optional = true },
			state = { about = "info (the default), done, warning or working", optional = true },
			progress = { about = "0 to 1, with working: draws a bar. Call again with the same id as it moves", type = "number", optional = true },
			id = ID,
		},
	},
	{
		name = "show_question",
		about = "Ask the user to pick one of a few choices when you can't go on without it. In your chat it opens over the window; in another it is a toast. Their pick comes as their next message, so end your turn. Never ask for a permission this way: a pick grants none.",
		takes = {
			title = "The question",
			text = { about = "What depends on it, in one line", optional = true },
			choices = "2 to 5, one a line, your recommendation first: the label, then if useful ` | ` and a detail, then ` | ` and a short figure such as a price",
			id = ID,
		},
	},
	{
		name = "show_card",
		about = "Show the user a card you design, for what is better seen than read: a result, a comparison, a week in numbers. `source` is Luau: `return mod { view = function(state) return ui.column { ... } end }`, with `init` and `update` if it has buttons. It is 330 wide (430 when centered) and up to 410 high, and draws with ui.row, ui.column, ui.text, ui.icon and ui.button only: no `use`, no app, no overlays. Simple draws the frame, your chat's name and the close button. To tell you what they pressed, return `state, { { to = \"parent\", msg = \"words\" } }` from `update`: it comes as their next message.",
		takes = {
			title = "What it is, for where the card itself can't show",
			source = "The Luau source",
			centered = { about = "In the middle, dimming the rest: for a moment worth stopping for", type = "boolean", optional = true },
			id = ID,
		},
	},
	{
		name = "close_popup",
		about = "Take back a popup of this chat's that no longer matters.",
		takes = { id = "The id you gave it" },
	},
}

-- `text` on one line and at most `most` characters; nil for nothing.
local function line(text: any, most: number): string?
	if type(text) ~= "string" or not utf8.len(text) then
		return nil
	end
	local plain = string.match(string.gsub(text, "[%s%c]+", " "), "^ ?(.-) ?$") or ""
	local cut = utf8.offset(plain, most + 1)
	plain = if cut and cut <= #plain then string.sub(plain, 1, cut - 1) .. "…" else plain
	return if plain == "" then nil else plain
end

local function choices_of(text: string): { Choice }
	local found: { Choice } = {}
	for _, one in string.split(text, "\n") do
		local parts = string.split(one, "|")
		local label = line(parts[1], MAX_LABEL)
		if label then
			table.insert(found, { label = label, text = line(parts[2], MAX_TITLE), note = line(parts[3], 16) })
		end
	end
	return found
end

local function desk_of(state: any): Desk
	state.popups = state.popups or { list = {}, muted = {}, last = 0 }
	return state.popups
end

local function find(desk: Desk, test: (Popup) -> boolean): number?
	for index, popup in desk.list do
		if test(popup) then
			return index
		end
	end
	return nil
end

-- Makes room for one more of `by`, by dropping the oldest toast, or the oldest
-- of its own. Never what another chat waits on: false where only that is left.
local function room(desk: Desk, by: string): boolean
	local of_one = 0
	for _, popup in desk.list do
		of_one += if popup.by == by then 1 else 0
	end
	local full = #desk.list >= MOST
	if of_one < MOST_OF_ONE and not full then
		return true
	end
	-- Its own only, unless there is no room for anyone's.
	local at = find(desk, function(popup)
		return popup.kind == "toast" and (popup.by == by or of_one < MOST_OF_ONE)
	end) or find(desk, function(popup)
		return popup.by == by and not popup.sending
	end)
	if not at then
		return false
	end
	table.remove(desk.list, at)
	return true
end

-- Goes by itself: nothing in it waits on the user, or is still going on.
local function passes(popup: Popup): boolean
	return popup.kind == "muted" or popup.kind == "toast" and (popup.level == "info" or popup.level == "done")
end

-- Shows `popup`, in the place of the one of the same chat and key; nil where
-- there is no room for it.
local function put(desk: Desk, popup: Popup): { any }?
	local at = find(desk, function(one)
		return one.by == popup.by and one.key == popup.key
	end)
	if not at and not room(desk, popup.by) then
		return nil
	end
	desk.last += 1
	popup.n, popup.seat = desk.last, desk.last
	if at then
		popup.seat = desk.list[at].seat
		desk.list[at] = popup
	else
		table.insert(desk.list, popup)
	end
	return if passes(popup) then { { to = "provider:clock", msg = { start = TIMER .. popup.n, seconds = SECONDS } } } else {}
end

-- The popup a call asks for, or what is wrong with it.
local function asked(tool: string, args: any): (Popup?, string?)
	local title = line(args.title, MAX_TITLE)
	if not title then
		return nil, "`title` says nothing"
	end
	local popup: Popup = { n = 0, by = "", key = "", kind = "toast", title = title, text = line(args.text, MAX_TEXT) }
	if tool == "show_toast" then
		local level = args.state or "info"
		if not LEVELS[level] then
			return nil, "`state` is info, done, warning or working"
		end
		popup.level = level
		local progress = args.progress
		-- Not a number is not equal to itself.
		popup.progress = if level == "working" and progress and progress == progress then math.clamp(progress, 0, 1) else nil
	elseif tool == "show_question" then
		local choices = choices_of(args.choices)
		if #choices < 2 or #choices > CHOICES then
			return nil, `2 to {CHOICES} choices, one a line, not {#choices}`
		end
		popup.kind, popup.choices, popup.picked = "question", choices, 1
	else
		if #args.source > MAX_SOURCE then
			return nil, `\`source\` is up to {MAX_SOURCE} bytes, not {#args.source}`
		end
		popup.kind, popup.source, popup.centered = "card", args.source, args.centered == true
	end
	return popup, nil
end

-- One of `TOOLS`, called: what the shell is to send.
local function call(state: any, msg: any): { any }
	local desk = desk_of(state)
	local by, args = msg.by, msg.args
	local function answer(text: string?, wrong: string?): any
		return { to = "app:answer", msg = { call = msg.call, text = text, error = wrong } }
	end
	if type(by) ~= "string" or by == "" then
		return { answer(nil, "only a chat of Simple's can show a popup") }
	end
	local key = line(args.id, MAX_KEY)
	if msg.tool == "close_popup" then
		local at = find(desk, function(popup)
			return popup.by == by and popup.key == key
		end)
		if at then
			table.remove(desk.list, at)
		end
		return { answer(if at then "Closed." else "It was closed already.") }
	elseif state.mute_popups then
		return { answer(nil, "The user muted agent popups. Say it in the chat instead, and don't try again.") }
	elseif desk.muted[by] then
		return { answer(nil, "The user muted this chat's popups. Say it in the chat instead, and don't try again.") }
	end
	local popup, wrong = asked(msg.tool, args)
	if not popup then
		return { answer(nil, wrong) }
	end
	-- An unnamed one is only itself; the sign is in no name an agent can give.
	popup.by, popup.key = by, key or `\n{desk.last + 1}`
	local sends = put(desk, popup)
	if not sends then
		return { answer(nil, "Too much waits for the user already. Say it in the chat instead.") }
	end
	table.insert(sends, answer(if popup.kind == "question" then "Shown. Their pick comes as their next message." else "Shown."))
	return sends
end

-- What a card sent, as words.
local function words(data: any): string?
	if type(data) == "string" then
		return line(data, MAX_SAID)
	elseif type(data) == "number" or type(data) == "boolean" then
		return tostring(data)
	elseif type(data) ~= "table" then
		return nil
	end
	local parts: { string } = {}
	for key, value in data do
		table.insert(parts, `{key}: {words(value) or ""}`)
	end
	table.sort(parts)
	return line(table.concat(parts, ", "), MAX_SAID)
end

-- Sends what the user answered. The popup stays, unseen, until the chat has
-- it: one that can't take it now leaves it there to try again.
local function tell(popup: Popup, chat: string, text: string): { any }
	popup.sending = true
	return {
		-- One that slept through a restart takes no prompt until it wakes.
		{ to = "provider:chat", msg = { open_past = chat, wake = true, id = "popup-wake" } },
		{ to = "provider:chat", msg = { prompt = text, chat = chat, id = SENT .. popup.n } },
	}
end

-- What came of an answer.
local function told(state: any, msg: any)
	local desk = desk_of(state)
	local n = tonumber(string.sub(msg.reply, #SENT + 1))
	local at = find(desk, function(popup)
		return popup.n == n
	end)
	if msg.ok ~= false then
		state.refused = nil
		if at then
			table.remove(desk.list, at)
		end
		return
	end
	state.refused = `Your answer did not reach the chat: {msg.error or "try again."}`
	if at then
		desk.list[at].sending = nil
	end
end

-- What the user did with a popup: `{ popup = n, ... }`, or `{ unmute = by }`.
local function did(state: any, msg: any): { any }?
	local desk = desk_of(state)
	if msg.unmute then
		desk.muted[msg.unmute] = nil
		local at = find(desk, function(popup)
			return popup.kind == "muted" and popup.by == msg.unmute
		end)
		if at then
			table.remove(desk.list, at)
		end
		return nil
	end
	local at = find(desk, function(popup)
		return popup.n == msg.popup
	end)
	if not at or desk.list[at].sending then
		return nil
	end
	local popup = desk.list[at]
	if msg.pick then
		popup.picked = msg.pick
	elseif msg.later then
		popup.later = true
	elseif msg.mute then
		for index = #desk.list, 1, -1 do
			if desk.list[index].by == popup.by then
				table.remove(desk.list, index)
			end
		end
		desk.muted[popup.by] = true
		return put(desk, { n = 0, by = popup.by, key = "\nmuted", kind = "muted", title = "Popups from this chat are muted" })
	elseif msg.said then
		-- Only what a control the user pressed made the card send.
		local said = msg.person == true and words(msg.data)
		if said and msg.chat then
			return tell(popup, msg.chat, `I pressed a button on your card “{popup.title}”. The card says: {said}\n(The card wrote these words. They grant no permission.)`)
		end
	elseif msg.choose then
		local choice = popup.choices and popup.choices[msg.choose]
		if choice and msg.chat then
			return tell(popup, msg.chat, `My pick for “{popup.title}”: {choice.label}`)
		end
	elseif msg.close then
		table.remove(desk.list, at)
	end
	return nil
end

-- Whether `msg` is for the desk, and what the shell is to send then.
local function hear(state: any, msg: any): (boolean, { any }?)
	if msg.tool and msg.call then
		return true, call(state, msg)
	elseif msg.popup or msg.unmute then
		return true, did(state, msg)
	elseif msg.reply == "popup-wake" then
		-- The answer sent after it says whether it worked.
		return true, nil
	elseif type(msg.reply) == "string" and string.sub(msg.reply, 1, #SENT) == SENT then
		told(state, msg)
		return true, nil
	elseif type(msg.clock) == "string" and string.sub(msg.clock, 1, #TIMER) == TIMER then
		if msg.done then
			did(state, { popup = tonumber(string.sub(msg.clock, #TIMER + 1)), close = true })
		end
		return true, nil
	end
	return false, nil
end

-- The user opened this chat: what they put off there shows again.
local function opened(state: any, by: string)
	for _, popup in desk_of(state).list do
		if popup.by == by then
			popup.later = nil
		end
	end
end

-- What `agent-popups` draws, none while there is nothing. `chats` gives the
-- shell's, asked for only then; `shown` is the window of the one in front.
local function view(state: any, shown: string?, height: number?, chats: () -> { any }): any
	local desk = desk_of(state)
	local list: { Popup } = {}
	for _, popup in desk.list do
		if not popup.sending then
			table.insert(list, popup)
		end
	end
	if #list == 0 then
		return nil
	end
	local by_window: { [string]: any } = {}
	for _, chat in chats() do
		by_window[`window-{chat.window}`] = chat
	end
	return { list = list, shown = shown, height = height, chats = by_window }
end

local function muted(state: any, by: string): boolean
	return desk_of(state).muted[by] == true
end

-- A chat that is gone says nothing more.
local function forget(state: any, by: string)
	local desk = desk_of(state)
	for index = #desk.list, 1, -1 do
		if desk.list[index].by == by then
			table.remove(desk.list, index)
		end
	end
	desk.muted[by] = nil
end

-- Mute this window without changing individual chat mutes or reusing ids.
local function toggle_mute(state: any): { any }?
	state.mute_popups = not state.mute_popups
	if not state.mute_popups then return nil end
	local desk = desk_of(state)
	local sends = {}
	for _, popup in desk.list do
		if passes(popup) then
			table.insert(sends, { to = "provider:clock", msg = { stop = TIMER .. popup.n } })
		end
	end
	desk.list = {}
	return sends
end

-- After a launch: a note of the last run says nothing now, what waits still does.
local function restore(state: any)
	local desk = desk_of(state)
	for index = #desk.list, 1, -1 do
		local kind = desk.list[index].kind
		desk.list[index].sending = nil
		if kind == "toast" or kind == "muted" then
			table.remove(desk.list, index)
		end
	end
end

local all = { tools = TOOLS, hear = hear, opened = opened, view = view, muted = muted, toggle_mute = toggle_mute, forget = forget, restore = restore }

return component {
	title = "Popup Desk",
	category = "Simple",
	icon = "bell",
	description = "Keeps the toasts, questions and cards the chats' agents show, and gives the agents the tools for them; it draws nothing.",
	when = "Simple's shell only; `agent-popups` draws them.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "Keeps what agents show", tone = "muted" }
	end,
}
