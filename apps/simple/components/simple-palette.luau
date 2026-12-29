-- Simple's command palette (⌘K): the chats that wait for the user, the last
-- ones, and what the menus, the activity bar and Settings offer, by name.
--
-- The shell draws it only while it shows, so `init` runs each time it opens.
-- A chat that waits can be answered here, as over the message box
-- (components/ask-answers). Return never answers, it opens the chat. Which
-- requests show their answers is settled as the palette opens: one that comes
-- later, or right after the first was answered, says so and has to be opened,
-- so a click never lands on a request the user has not read.

local ask_answers = use "ask-answers"
local kbd = use "kbd"
local key_hints = use "key-hints"
local palette_entries = use "palette-entries"
local entries: any = palette_entries { data = true }

type State = {
	query: string,
	-- The entry the arrows are on; until they move, the first.
	at: string?,
	-- What waited as it opened, by chat: the permission's id.
	asks: { { chat: string, permission: any } },
	-- Counts the provider's answers, which are kept beside the state.
	read: number,
}

type Props = {
	id: string?,
	-- What `palette-told` picked of the shell's `app`, and what `simple-apps`
	-- returned.
	app: any,
	apps: any,
	-- The chat shown, left out.
	current: string?,
	mute_popups: boolean?,
	-- How often each entry was chosen, the later ones counting more.
	used: { [string]: number }?,
	-- Nothing but the field to write in shows behind it.
	launcher: boolean?,
}

-- One line of the list: a heading, or an entry with the number that picks it.
type Line = { heading: string?, entry: any, number: number? }

-- How many chats show before anything is typed, and how much of what is found.
local RECENT = 5
local FOUND = 12
local WIDTH = 620
-- What shows around it in a small window.
local MARGIN = 28

-- The provider's rows: as the state is saved, and chats are not to be twice.
local rows: { any }? = nil

local function trimmed(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
end

local function agent_of(app: any): string
	local id = app.chat.default or "claude"
	local offered = app.chat.controls and app.chat.controls[id]
	return if offered and offered.name then offered.name else string.upper(string.sub(id, 1, 1)) .. string.sub(id, 2)
end

-- What the search and a new chat make of the words.
local function with_words(words: string, found: boolean, app: any): { any }
	local out = { { id = "words:search", label = `Search messages for “{words}”`, icon = "search", pick = { search = words } } } :: { any }
	if not found and app.chat and app.chat.available then
		table.insert(out, { id = "words:ask", label = `Ask {agent_of(app)} to find it`, said = "In a new chat, which looks through your chats", icon = "sparkles", shortcut = "alt-enter", pick = { start = `Find the chat I had about this, and show it to me: {words}` } })
		table.insert(out, { id = "words:new", label = "Start a new chat with this", icon = "square-pen", shortcut = "secondary-enter", pick = { start = words } })
	end
	return out
end

-- The list, and whether anything has the name typed.
local function lines_of(props: Props, state: State): ({ Line }, boolean)
	local out: { Line } = {}
	local count = 0
	local function add(entry: any)
		if entry.chat and count < 9 then
			count += 1
			table.insert(out, { entry = entry, number = count })
		else
			table.insert(out, { entry = entry })
		end
	end
	local chats = entries.chats(props.app, rows, props.current)
	local rest = entries.rest(props.app, props.apps, props.current, props.mute_popups)
	local words = trimmed(state.query)
	if words ~= "" then
		local all = table.move(rest, 1, #rest, #chats + 1, table.clone(chats))
		local found = entries.find(all, words, props.used or {})
		for index = 1, math.min(#found, FOUND) do
			add(found[index])
		end
		for _, entry in with_words(words, #found > 0, props.app) do
			add(entry)
		end
		return out, #found > 0
	end
	local by_id, first = {}, {}
	for _, entry in chats do
		by_id[entry.chat] = entry
	end
	for _, ask in state.asks do
		if by_id[ask.chat] then
			if #out == 0 then
				table.insert(out, { heading = "Needs you" })
			end
			first[ask.chat] = true
			add(by_id[ask.chat])
		end
	end
	local recent = 0
	for _, entry in chats do
		if recent < RECENT and not first[entry.chat] then
			if recent == 0 then
				table.insert(out, { heading = "Recent chats" })
			end
			recent += 1
			add(entry)
		end
	end
	table.insert(out, { heading = "Actions" })
	for _, entry in rest do
		if entry.first then
			add(entry)
		end
	end
	return out, true
end

-- The line the arrows are on.
local function place(lines: { Line }, at: string?): number
	local first = 0
	for index, line in lines do
		if line.entry and first == 0 then
			first = index
		end
		if line.entry and line.entry.id == at then
			return index
		end
	end
	return first
end

local function step(state: State, lines: { Line }, by: number)
	local index = place(lines, state.at)
	repeat
		index = (index - 1 + by) % #lines + 1
	until lines[index].entry
	state.at = lines[index].entry.id
end

-- The answers of a chat's request, if it is the one that waited as it opened.
local function answers_of(state: State, entry: any): { any }
	for _, ask in state.asks do
		if entry.ask and ask.chat == entry.chat and ask.permission == entry.ask.id then
			return ask_answers { chat = entry.chat, permission = entry.ask } :: any
		end
	end
	return {}
end

local function small(text: string, wrap: boolean?): any
	return ui.text { text, size = "small", tone = "muted", truncate = not wrap, wrap = wrap }
end

local function shown_keys(keys: string, mac: boolean): any
	return kbd { keys = if mac then keys else (string.gsub(keys, "secondary", "ctrl")), small = true, plain = true }
end

local function row_of(line: Line, on: boolean, state: State, mac: boolean): any
	local entry = line.entry
	local typed = trimmed(state.query) ~= ""
	local ask = entry.ask
	local answers = answers_of(state, entry)
	local said = entry.said
	if ask then
		said = if ask.guest then `{ask.guest}: {ask.guest_text or ask.title or ""}` elseif ask.question then ask.question.text else ask.title
	end
	local stands = if ask then "Needs you" elseif entry.working then "Working" else entry.time
	local keys = if line.number then `secondary-{line.number}` else entry.shortcut
	return ui.row {
		key = string.sub((string.gsub(entry.id, "[^%w%-_]", "-")), 1, 64),
		class = "simple-palette-row",
		align = "center",
		shrink = false,
		selection = ui.selection("keyboard_cursor", on),
		msg = { pick = entry.id },
		ui.icon { name = entry.icon, class = "simple-palette-icon" },
		ui.column {
			grow = true,
			gap = "none",
			ui.row {
				gap = "small",
				align = "center",
				ui.text { entry.label, truncate = true, weight = if entry.chat then "medium" else nil },
				(ask or entry.working) and ui.row { class = if ask then "simple-palette-asks" else "simple-palette-works", width = 7, height = 7, shrink = false },
				stands and ui.row { hug = true, shrink = false, small(stands) },
			},
			-- What is allowed shows whole.
			said and said ~= "" and small(said, #answers > 0),
		},
		#answers > 0 and ui.row { gap = "small", align = "center", shrink = false, table.unpack(answers) },
		typed and entry.tag and ui.row { hug = true, shrink = false, small(entry.tag) },
		keys and ui.row { hug = true, shrink = false, shown_keys(keys, mac) },
	}
end

return component<<Props>> {
	title = "Simple Palette",
	category = "Simple",
	icon = "command",
	description = "Simple's command palette: chats that wait for an answer, the last chats and every action, found by name.",
	when = "Simple's shell only, while its `state.palette` is set. It tells the shell `{ palette = <what was picked>, id }`, or `{ palette = false }` as it closes, and hears the answer to `palette:chats`.",
	props = {
		["app"] = "what `palette-told` picked of the shell's `app`, never the whole of it: every chat would be copied for each word an agent writes",
		["apps"] = "what `simple-apps` returned",
		["current"] = "the id of the chat shown, left out",
		["mute_popups"] = "agent popups are muted in this window",
		["used"] = "how often each entry was chosen, which the shell keeps",
		["launcher"] = "Simple is only the field to write in: the palette takes its place",
	},
	styles = {
		[".simple-palette"] = { padding = 0, radius = 14, border = "all", border_color = "border", background = "background", shadow = "0 24px 48px -12px #00000055" },
		[".simple-palette:launcher"] = { shadow = "none" },
		[".simple-palette-field"] = { padding = { 14, 18 }, gap = 10, border = "bottom", border_color = "border" },
		[".simple-palette-input"] = { border = "none", background = "#00000000", padding = 0, size = "large" },
		[".simple-palette-list"] = { padding = 6, gap = 0 },
		[".simple-palette-heading"] = { padding = { 8, 10, 4, 10 } },
		[".simple-palette-row"] = { padding = { 7, 10 }, radius = 7, gap = 10 },
		[".simple-palette-row:hover"] = { background = "list-hover" },
		[".simple-palette-row:selected"] = { background = "accent/15" },
		[".simple-palette-icon"] = { color = "muted-foreground" },
		[".simple-palette-asks"] = { background = "warning", radius = 4 },
		[".simple-palette-works"] = { background = "success", radius = 4 },
		[".simple-palette-none"] = { padding = { 14, 12 } },
		[".simple-palette-foot"] = { padding = { 4, 16 }, radius = { 0, 0, 13, 13 }, border = "top", border_color = "border", background = "muted/40" },
	},
	example = { id = "example", app = { mods = {}, kinds = {}, window = {} }, apps = { kept = {}, recent = {}, all = {} } },

	init = function(_: State?, props: Props)
		rows = nil
		local asks = {}
		for _, chat in (props.app.chat and props.app.chat.chats) or {} do
			local ask = entries.asked(chat)
			if chat.owner == "shell" and chat.id ~= props.current and ask then
				table.insert(asks, { chat = chat.id, permission = ask.id })
			end
		end
		local state: State = { query = "", at = nil, asks = asks, read = 0 }
		return state
	end,

	update = function(state: State, msg: any, props: Props)
		if type(msg) ~= "table" then
			return state
		elseif msg.reply == "palette:chats" then
			rows = if msg.ok then msg.rows else nil
			state.read += 1
			return state
		elseif msg.msg == "close" then
			return state, { { to = "parent", msg = { palette = false } } }
		elseif msg.msg == "query" then
			state.query, state.at = msg.value or "", nil
			return state
		end
		local lines = lines_of(props, state)
		if msg.move then
			step(state, lines, msg.move)
			return state
		end
		local chosen: any = nil
		if msg.msg == "run" then
			chosen = lines[place(lines, state.at)].entry
		end
		for _, line in lines do
			if line.entry and (line.entry.id == msg.pick or (msg.number ~= nil and line.number == msg.number)) then
				chosen = line.entry
			end
		end
		if not chosen then
			return state
		end
		return state, { { to = "parent", msg = { palette = chosen.pick, id = chosen.id } } }
	end,

	build = function(props: Props, state: State)
		local lines, found = lines_of(props, state)
		local at = place(lines, state.at)
		local window = props.app.window or {}
		local mac = window.platform == nil or window.platform == "macos"
		local children: { any } = {}
		for index, line in lines do
			if line.heading then
				table.insert(children, ui.row { class = "simple-palette-heading", shrink = false, small(line.heading) })
			else
				table.insert(children, row_of(line, index == at, state, mac))
			end
		end
		local keys: { [string]: any } = {
			up = { move = -1 }, down = { move = 1 }, ["ctrl-p"] = { move = -1 }, ["ctrl-n"] = { move = 1 },
			["shift-tab"] = { move = -1 }, tab = { move = 1 }, escape = { msg = "close" },
			["alt-enter"] = { pick = "words:ask" }, ["secondary-enter"] = { pick = "words:new" },
		}
		for number = 1, 9 do
			keys[`secondary-{number}`] = { number = number }
		end
		local height = window.height or 480
		return ui.overlay {
			open = true,
			dismiss = { msg = "close" },
			place = "top",
			backdrop = not props.launcher,
			width = math.min(WIDTH, (window.width or 680) - MARGIN),
			class = "simple-palette",
			state = if props.launcher then "launcher" else nil,
			content = ui.column {
				gap = "none",
				ui.row {
					class = "simple-palette-field",
					align = "center",
					shrink = false,
					ui.icon { name = "search", class = "simple-palette-icon" },
					ui.input { id = "query", class = "simple-palette-input", grow = true, value = state.query, placeholder = "Go to a chat, or do something…", change = { msg = "query" }, submit = { msg = "run" }, focus = true, keys = keys },
				},
				not found and ui.row { class = "simple-palette-none", shrink = false, justify = "center", small "No chat or action has that name" },
				ui.column { class = "simple-palette-list", scroll = true, scroll_to = at, max_height = math.clamp(height - 190, 160, 520), table.unpack(children) },
				ui.row { class = "simple-palette-foot", shrink = false, key_hints { hints = { { keys = "up down", label = "move" }, { keys = "enter", label = "open" }, { keys = "escape", label = "close" } } } },
			},
		}
	end,
}
