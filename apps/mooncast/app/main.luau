-- The launcher: a bar that grows into a list as you type, what you copied
-- beside a preview, and a small agent. The window around it is transparent
-- and never changes size; the card grows inside it.
--
-- Plugins add rows: a mod hears each query on `launcher/query` and answers on
-- `launcher/rows/<its name>` (README.md, "Plugins").

local chat_colors: any = use "chat-colors"
local chat_markdown = use "chat-markdown"
local kbd = use "kbd"

type Row = {
	id: string,
	title: string,
	detail: string?,
	-- A picture's path, or else a named icon.
	icon: string?,
	glyph: string?,
	running: boolean?,
	-- What Return does: opens an app, copies text, changes the mode, or
	-- tells the plugin the row is from.
	open: string?,
	copy: string?,
	mode: string?,
	from: string?,
	-- The row's own id, as its plugin gave it.
	run: any?,
	tool: any?,
	-- Turns opening at login on or off.
	login: boolean?,
	quit: boolean?,
}

type State = {
	mode: string,
	text: string,
	picked: number,
	-- The id of the row the arrows went to, which stays picked, and on
	-- screen, as others come.
	held: any?,
	-- What `provider/index` last said.
	index: any,
	-- Each plugin's rows, by its name.
	offered: { [string]: any },
	-- Return was pressed before the results for `text` came.
	waiting: boolean?,
	run: string?,
	-- Why the last question's agent did not start.
	trouble: string?,
	asked: number,
	-- The last question went out, and its run is not known yet.
	starting: boolean?,
	-- What `provider/tools` last said, and the MCP tool being filled in: its
	-- name, and what was typed for each of its fields so far.
	tools: any,
	tool: any?,
	typed: { [string]: string },
	step: number,
	-- What was wrong with the field to type again.
	refused: string?,
	-- The call went out: Return again must not run it twice.
	sent: boolean?,
}

local MODES = {
	search = { hint = "Search…", icon = "search", width = 620 },
	clips = { hint = "Search what you copied…", icon = "clipboard", width = 820 },
	agent = { hint = "Ask anything…", icon = "sparkles", width = 720 },
	tool = { hint = "", icon = "wrench", width = 720 },
}
local ROWS = 8
local KEPT = 2
local ROW = 40
local INSTRUCTIONS = "You answer inside a small launcher window. Reply in a few short sentences of Markdown, the answer first. Use a tool only when the question cannot be answered without one."

local INDEX = "provider:index"
local TOOLS = "provider:tools"
local HIDE = { to = "app:command", msg = "close-window" }

local function commands(state: State): { Row }
	local text = state.text
	local rows: { Row } = {}
	local typed = string.lower(text)
	if string.find("clipboard history", typed, 1, true) then
		table.insert(rows, { id = "clips", title = "Clipboard History", glyph = "clipboard", mode = "clips" })
	end
	if #typed > 1 and string.find("open mooncast at login", typed, 1, true) then
		local on = state.index.login == true
		table.insert(rows, {
			id = "login", title = "Open Mooncast at Login", glyph = "log-in", login = not on,
			detail = if on then "On. Return turns it off" else "Off. Return turns it on",
		})
	end
	if #typed > 1 and string.find("quit mooncast", typed, 1, true) then
		table.insert(rows, { id = "quit", title = "Quit Mooncast", glyph = "power", quit = true })
	end
	table.insert(rows, { id = "ask", title = `Ask “{text}”`, glyph = "sparkles", mode = "agent" })
	return rows
end

-- The MCP tools whose name, or server and name, hold every word typed: those
-- the provider found, which are for what was typed before until it answers.
local function tools(state: State): { Row }
	local rows: { Row } = {}
	if #state.text < 2 then
		return rows
	end
	for _, tool in state.tools.tools or {} do
		local name = string.lower(`{tool.server} {tool.title}`)
		local all = true
		for word in string.gmatch(string.lower(state.text), "%S+") do
			all = all and string.find(name, word, 1, true) ~= nil
		end
		if all and #rows < 4 then
			table.insert(rows, { id = tool.name, title = tool.title, detail = tool.server, glyph = "wrench", tool = tool })
		end
	end
	return rows
end

-- The tool's call. One refused never went out: its field is typed again.
local function called(state: State): any
	local call = state.tools.call
	return if call and call.state ~= "refused" then call else nil
end

-- Goes to a field of the tool, with what was typed there before.
local function step_to(state: State, step: number)
	local field = state.tool.fields[step]
	state.step, state.refused, state.sent = step, nil, nil
	state.text = field and state.typed[field.name] or ""
end

-- The rows plugins answered to what is typed.
local function offered(state: State): { Row }
	local rows: { Row } = {}
	local names = {}
	for name in state.offered do
		table.insert(names, name)
	end
	table.sort(names)
	for _, name in names do
		local offer = state.offered[name]
		if offer.query == state.text and type(offer.rows) == "table" then
			for at, row in ipairs(offer.rows) do
				if at <= 3 and type(row) == "table" and type(row.title) == "string" then
					table.insert(rows, {
						id = `{name}:{row.id or at}`, title = row.title, detail = row.detail,
						glyph = row.icon or "puzzle", copy = row.copy, from = name, run = row.id or at,
					})
				end
			end
		end
	end
	return rows
end

-- The rows for what is typed: plugins' answers, apps, MCP tools, then
-- commands. The commands always have their place, as nothing else opens the
-- clipboard, quits or asks the agent; and no kind crowds another out: each
-- leaves the ones after it their first `KEPT`. A row the arrows went to is
-- not pushed out either: it takes the last place of its kind.
local function results(state: State): { Row }
	if state.text == "" then
		return {}
	end
	local apps: { Row } = {}
	for _, app in state.index.rows or {} do
		table.insert(apps, { id = app.id, title = app.title, icon = app.icon, detail = app.detail, running = app.running, open = app.id })
	end
	local kinds, last = { offered(state), apps, tools(state) }, commands(state)
	local rows: { Row } = {}
	for at, kind in kinds do
		local room = ROWS - #last - #rows
		for after = at + 1, #kinds do
			room -= math.min(KEPT, #kinds[after])
		end
		room = math.max(room, 1)
		for place, row in kind do
			if place <= room then
				table.insert(rows, row)
			elseif row.id == state.held then
				rows[#rows] = row
			end
		end
	end
	for _, row in last do
		table.insert(rows, row)
	end
	return rows
end

local function rows_of(state: State): { any }
	return if state.mode == "clips" then state.index.clips or {} else results(state)
end

local function picked_id(state: State): any
	local row = rows_of(state)[state.picked]
	return row and row.id
end

-- Whether the rows on screen are for what is typed.
local function settled(state: State): boolean
	if state.mode == "clips" then
		return state.text == state.index.clip_query
	end
	return state.text == state.index.query and state.text == (state.tools.query or state.text)
end

-- Picks the row `id` again, wherever it is now, or without one the same
-- place. None is picked once that row is gone: Return must not take another.
local function pick(state: State, id: any?)
	local rows = rows_of(state)
	for at, row in rows do
		if id ~= nil and row.id == id then
			state.picked = at
			return
		end
	end
	if id ~= nil and state.mode == "search" then
		state.picked = 0
		return
	end
	state.picked = math.clamp(state.picked, 1, math.max(1, #rows))
end

-- Stops the agent, unless it is done: once left, nothing shows its answer or
-- what it asks, and it would wait for that forever.
local function stop(state: State): { any }
	state.starting = nil
	return if state.run then { { to = "provider:acp", msg = { cancel = state.run } } } else {}
end

local function rest(state: State): { any }
	local messages = if state.mode == "agent" then stop(state) else {}
	state.mode, state.text, state.picked, state.waiting, state.held = "search", "", 1, nil, nil
	state.tool, state.typed, state.step, state.sent, state.refused = nil, {}, 1, nil, nil
	table.insert(messages, { to = TOOLS, msg = { cancel = true } })
	table.insert(messages, { to = INDEX, msg = { query = "" } })
	table.insert(messages, { to = INDEX, msg = { clips = "" } })
	return messages
end

local function enter(state: State, mode: string): { any }
	state.mode, state.text, state.picked, state.waiting, state.held = mode, "", 1, nil, nil
	if mode == "agent" then
		-- Its program starts while the question is typed.
		return { { to = "provider:acp", msg = { warm = true } } }
	end
	return { { to = INDEX, msg = { clips = "" } } }
end

local function ask(state: State, words: string): { any }
	local messages = stop(state)
	state.mode, state.text, state.run, state.trouble = "agent", "", nil, nil
	state.asked += 1
	state.starting = true
	table.insert(messages, {
		to = "provider:acp",
		msg = { start = words, id = `ask-{state.asked}`, instructions = `{INSTRUCTIONS}\n\n{chat_colors {}}` },
	})
	return messages
end

local function run(state: State, row: Row): { any }
	if row.quit then
		return { { to = "app:command", msg = "quit" } }
	elseif row.login ~= nil then
		-- Stays up: the row then says what it is now.
		return { { to = INDEX, msg = { login = row.login } } }
	elseif row.tool then
		state.mode, state.text, state.picked = "tool", "", 1
		state.tool, state.typed, state.step, state.sent, state.refused = row.tool, {}, 1, nil, nil
		return {}
	elseif row.mode == "agent" then
		return ask(state, state.text)
	elseif row.mode then
		return enter(state, row.mode)
	elseif row.open then
		return { HIDE, { to = INDEX, msg = { open = row.open } } }
	elseif row.copy then
		return { HIDE, { to = INDEX, msg = { copy = row.copy } } }
	elseif row.from then
		return { HIDE, { to = row.from, msg = { run = row.run } } }
	end
	return {}
end

-- Return while a tool is filled in: the next field, then the call, which
-- the user has seen whole by then, then its answer on the clipboard.
local function fill(state: State): { any }
	local tool, call = state.tool, called(state)
	if call and call.state == "failed" then
		-- Back to the first field, all as it was typed, to try again.
		step_to(state, 1)
		return { { to = TOOLS, msg = { cancel = true } } }
	elseif call then
		return if call.state == "done" then { HIDE, { to = INDEX, msg = { copy = call.text } } } else {}
	elseif not tool then
		return {}
	end
	local field = tool.fields[state.step]
	if not field then
		if state.sent then
			return {}
		end
		state.sent = true
		return { { to = TOOLS, msg = { call = tool.name, typed = state.typed } } }
	elseif state.text == "" and field.needed then
		return {}
	end
	state.typed[field.name] = state.text
	step_to(state, state.step + 1)
	return {}
end

-- Return, or a click (`clicked`), which is on a row of those on screen,
-- whatever was typed since.
local function pressed(state: State, clicked: boolean?): { any }
	if state.mode == "tool" then
		return fill(state)
	end
	if state.mode == "agent" then
		return if state.text ~= "" then ask(state, state.text) else {}
	elseif state.mode == "clips" then
		if state.index.clip_query ~= state.text and not clicked then
			-- Those on screen are for what was typed before.
			state.waiting = true
			return {}
		end
		local clip = (state.index.clips or {})[state.picked]
		return if clip then { HIDE, { to = INDEX, msg = { copy_clip = clip.id } } } else {}
	elseif state.text == "" then
		return {}
	elseif not settled(state) and not clicked then
		-- The rows on screen are for what was typed before.
		state.waiting = true
		return {}
	end
	local row = results(state)[state.picked]
	return if row then run(state, row) else {}
end

local function picture(row: Row)
	if row.icon and row.icon ~= "" then
		return ui.image { row.icon, width = 26, height = 26 }
	end
	return ui.row {
		class = "cast-tile", width = 26, height = 26, align = "center", justify = "center",
		ui.icon { row.glyph or "box", size = "small" },
	}
end

local function hint(label: string, keys: string)
	return ui.row {
		align = "center", style = { gap = 6 },
		ui.text { label, size = "small", tone = "muted" }, kbd { keys = keys },
	}
end

local function list(state: State)
	local rows = {}
	for at, row in results(state) do
		table.insert(rows, ui.row {
			class = "cast-row", height = ROW, align = "center", selected = at == state.picked,
			msg = { pick = row.id },
			picture(row),
			ui.text { row.title, weight = "medium", truncate = true },
			row.running and ui.row { class = "cast-dot", width = 5, height = 5 },
			row.detail and ui.text { row.detail, size = "small", tone = "muted", truncate = true },
		})
	end
	return ui.column {
		gap = "none", ui.divider {}, ui.column { class = "cast-list", gap = "none", table.unpack(rows) },
		-- Else a server that is not there looks like one without tools.
		state.tools.error and ui.row {
			class = "cast-foot", height = 32, align = "center",
			ui.text { `MCP tools: {state.tools.error}`, size = "small", tone = "muted", truncate = true },
		},
	}
end

local function top(state: State, mac: boolean)
	local apps = {}
	for at, app in state.index.top or {} do
		table.insert(apps, ui.row {
			class = "cast-top", align = "center", msg = { top = at }, tooltip = app.title,
			picture { id = app.id, title = app.title, icon = app.icon },
			ui.text { if mac then `⌘{at}` else `Ctrl {at}`, size = "small", tone = "muted" },
		})
	end
	return ui.row { align = "center", gap = "small", table.unpack(apps) }
end

local function clips(state: State)
	local found = state.index.clips or {}
	local clip = found[state.picked]
	if not clip then
		return ui.column {
			gap = "none", ui.divider {},
			ui.row { height = 90, align = "center", justify = "center",
				ui.text { if state.text == "" then "Text you copy from now on shows here." else "Nothing copied has that.", tone = "muted" } },
		}
	end
	local function fact(name: string, value: string)
		return ui.row { ui.text { name, size = "small", tone = "muted" }, ui.spacer {}, ui.text { value, size = "small" } }
	end
	return ui.column {
		gap = "none", ui.divider {},
		ui.row {
			height = 344, gap = "none", align = "stretch",
			ui.column {
				width = 340, gap = "none", style = { border = "right", border_color = "border", padding = { 8, 0 } },
				ui.list {
					id = "clips", count = #found, row_height = ROW, scroll_to = state.picked, grow = true,
					row = function(at)
						local row = found[at]
						return ui.row {
							class = "cast-row", height = ROW, align = "center", selected = at == state.picked,
							msg = { pick = row.id },
							ui.icon { if row.link then "link" else "file-text", tone = "muted" },
							ui.row { grow = true, ui.text { row.title, truncate = true } },
							ui.text { row.ago, size = "small", tone = "muted" },
						}
					end,
				},
			},
			ui.column {
				grow = true, style = { padding = 18, gap = 10 },
				ui.column { class = "cast-preview", grow = true, scroll = true, ui.text { clip.text, style = { font = "mono" } } },
				fact("Copied from", clip.from or "Unknown"),
				fact("Length", `{clip.characters} characters`),
			},
		},
		ui.row {
			class = "cast-foot", height = 40, align = "center",
			ui.text { "Kept in memory until Mooncast quits", size = "small", tone = "muted" },
			ui.spacer {}, hint("Copy", "enter"), hint("Back", "escape"),
		},
	}
end

local function answer(state: State, app: any)
	local shown
	for _, each in (app.acp and app.acp.runs) or {} do
		if each.id == state.run then
			shown = each
		end
	end
	if not shown and state.trouble then
		return ui.row { class = "cast-answer", ui.text { state.trouble, tone = "danger" } }
	elseif not shown then
		return state.starting and ui.row { class = "cast-answer", ui.text { "Starting…", tone = "muted" } } or nil
	end
	local parts = { ui.text { shown.text, size = "small", tone = "muted" } }
	if shown.message and shown.message ~= "" then
		table.insert(parts, chat_markdown { text = shown.message })
	end
	local working = shown.status == "starting" or shown.status == "running"
	if working then
		table.insert(parts, ui.row { align = "center", gap = "small",
			ui.icon { "loader-circle", spin = true, tone = "muted" },
			ui.text { if shown.status == "starting" then `Starting {shown.agent_title}…` else "Working…", size = "small", tone = "muted" } })
	end
	if shown.question then
		local choices = {}
		for _, option in shown.question.options do
			-- One answer at a time: the provider refuses "always".
			if option.kind == "allow_once" or option.kind == "reject_once" then
				table.insert(choices, ui.button { option.name, small = true, to = "provider:acp", msg = { answer = shown.id, option = option.id, question = shown.question.id } })
			end
		end
		table.insert(parts, ui.text { shown.question.title, weight = "medium" })
		table.insert(parts, if shown.question.input
			then ui.column { class = "cast-preview", ui.text { shown.question.input, size = "small", style = { font = "mono" } } }
			else ui.text { "It did not say with what.", size = "small", tone = "muted" })
		table.insert(parts, ui.row { gap = "small", table.unpack(choices) })
	end
	if shown.error then
		table.insert(parts, ui.text { shown.error, tone = "danger" })
	end
	return ui.column {
		gap = "none", ui.divider {}, ui.row { height = 8 },
		ui.column { class = "cast-answer", max_height = 400, scroll = true, table.unpack(parts) },
	}
end

-- A tool: what it does, what it will be given, then what it answered.
local function tool_body(state: State)
	local tool, call = state.tool, called(state)
	if not tool then
		return nil
	end
	local parts: { any } = {
		ui.row { align = "center", gap = "small",
			ui.text { tool.title, weight = "medium" }, ui.text { tool.server, size = "small", tone = "muted" } },
	}
	if tool.detail ~= "" and not call then
		table.insert(parts, ui.text { tool.detail, size = "small", tone = "muted" })
	end
	for at, field in tool.fields do
		if at < state.step then
			table.insert(parts, ui.row { align = "start",
				ui.row { width = 130, ui.text { field.title, size = "small", tone = "muted" } },
				ui.row { grow = true, ui.text { if state.typed[field.name] == "" then "—" else state.typed[field.name] } } })
		end
	end
	local field = tool.fields[state.step]
	if call then
		if call.state == "running" then
			table.insert(parts, ui.row { align = "center", gap = "small",
				ui.icon { "loader-circle", spin = true, tone = "muted" }, ui.text { "Running…", size = "small", tone = "muted" } })
		elseif call.state == "failed" then
			table.insert(parts, ui.text { call.text, tone = "danger" })
			table.insert(parts, ui.row { ui.spacer {}, hint("Edit and try again", "enter") })
		else
			-- Plain text: it is a server's, and may hold anything.
			table.insert(parts, ui.column { class = "cast-preview", ui.text { call.text } })
			table.insert(parts, ui.row { ui.spacer {}, hint("Copy", "enter") })
		end
	elseif field then
		local about = field.detail
		if field.choices then
			about = `One of: {table.concat(field.choices, ", ")}`
		end
		if state.refused then
			table.insert(parts, ui.text { state.refused, tone = "danger" })
		end
		if about ~= "" then
			table.insert(parts, ui.text { about, size = "small", tone = "muted" })
		end
	else
		table.insert(parts, ui.row { align = "center",
			ui.text { `Runs on {if tool.server == "" then "the server" else tool.server}, and may change things there.`, size = "small", tone = "muted" },
			ui.spacer {}, hint("Run", "enter") })
	end
	return ui.column {
		gap = "none", ui.divider {}, ui.row { height = 8 },
		ui.column { class = "cast-answer", max_height = 400, scroll = true, table.unpack(parts) },
	}
end

return mod<<State>> {
	window = { titlebar = "hidden", size = { width = 900, height = 580 }, remember = false },
	about = { version = "0.1", description = "A launcher on Moonframe." },
	-- No plugin may type here or press Return: it runs tools and opens apps for the user.
	guarded = true,
	-- It holds what was copied, typed and answered, and starts anew each time.
	saved = false,
	subscribe = { "provider/index", "provider/tools", "launcher/rows/*", "app/window" },

	init = function(previous, _, restored)
		local state: State = if previous and not restored
			then previous
			else { mode = "search", text = "", picked = 1, index = {}, offered = {}, asked = 0, tools = {}, typed = {}, step = 1 }
		return state
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.topic == "provider/index" then
			state.index = msg.value
			pick(state, state.held)
			if state.waiting and settled(state) then
				state.waiting = nil
				return state, pressed(state)
			end
		elseif msg.topic == "provider/tools" then
			-- They come late, above rows on screen: Return stays on its own.
			local id = state.held
			if not id and state.mode == "search" and settled(state) and state.tools.query == state.text then
				id = picked_id(state)
			end
			state.tools = msg.value
			local call = state.tools.call
			if state.mode == "tool" and state.sent and call and call.state == "refused" then
				local step = 1
				for at, field in state.tool.fields do
					step = if field.name == call.field then at else step
				end
				step_to(state, step)
				state.refused = call.text
				return state, { { to = TOOLS, msg = { cancel = true } } }
			end
			pick(state, id)
			if state.waiting and settled(state) then
				state.waiting = nil
				return state, pressed(state)
			end
		elseif msg.topic == "app/window" then
			if msg.value.active then
				return state, { { to = INDEX, msg = { shown = true } }, { to = TOOLS, msg = { shown = true } } }
			elseif state.mode ~= "agent" and state.mode ~= "tool" then
				-- Back to the bar while hidden, so the next press shows it.
				return state, rest(state)
			end
		elseif msg.topic then
			local name = string.match(msg.topic, "^launcher/rows/(.+)$")
			if name and type(msg.value) == "table" then
				state.offered[name] = msg.value
				pick(state, state.held)
			end
		elseif msg.msg == "typed" then
			state.text, state.picked, state.waiting, state.held = msg.value, 1, nil, nil
			if state.mode == "tool" then
				state.refused = nil
				if not (state.tool and state.tool.fields[state.step]) then
					-- Nothing left to type.
					state.text = ""
				end
			elseif state.mode == "clips" then
				return state, { { to = INDEX, msg = { clips = state.text } } }
			elseif state.mode == "search" then
				return state, {
					{ to = INDEX, msg = { query = state.text } },
					{ to = "topic:launcher/query", msg = { text = state.text } },
					{ to = TOOLS, msg = { query = state.text } },
				}
			end
		elseif msg.msg == "enter" then
			return state, pressed(state)
		elseif msg.msg == "up" or msg.msg == "down" then
			local last = math.max(1, #rows_of(state))
			local step = if msg.msg == "up" then -1 else 1
			state.picked = (math.max(state.picked, if step < 0 then 1 else 0) - 1 + step) % last + 1
			-- Rows for what was typed before go: the place is meant then.
			state.held = if settled(state) then picked_id(state) else nil
		elseif msg.msg == "tab" then
			if state.mode == "search" and state.text ~= "" then
				return state, ask(state, state.text)
			end
			return state, if state.mode == "agent" or state.mode == "tool" then rest(state) else enter(state, "agent")
		elseif msg.msg == "escape" then
			if state.mode == "search" and state.text == "" then
				return state, { HIDE }
			end
			return state, rest(state)
		elseif msg.msg == "outside" then
			return state, { HIDE }
		elseif msg.pick then
			-- By its id: others may have come since it was drawn.
			pick(state, msg.pick)
			return state, if picked_id(state) == msg.pick then pressed(state, true) else {}
		elseif msg.top then
			local app = (state.index.top or {})[msg.top]
			if app then
				return state, { HIDE, { to = INDEX, msg = { open = app.id } } }
			end
		elseif msg.reply and msg.action == "start" then
			if not state.starting or msg.reply ~= `ask-{state.asked}` then
				-- The question was left, or another asked, before it started.
				return state, msg.run and { { to = "provider:acp", msg = { cancel = msg.run } } } or nil
			end
			state.run, state.starting = msg.run, nil
			state.trouble = if msg.ok then nil else msg.error or "The agent did not start."
		end
		return state
	end,

	view = function(state, app)
		local mode = MODES[state.mode] or MODES.search
		local body
		if state.mode == "clips" then
			body = clips(state)
		elseif state.mode == "agent" then
			body = answer(state, app)
		elseif state.mode == "tool" then
			body = tool_body(state)
		elseif state.text ~= "" then
			body = list(state)
		end
		local placeholder = mode.hint
		if state.mode == "tool" then
			local tool = state.tool
			local field = tool and tool.fields[state.step]
			placeholder = if field then `{field.title}{if field.needed then "" else " (optional)"}…` else (if tool then tool.title else "")
		end
		local keys: { [string]: any } = { up = "up", down = "down", tab = "tab", escape = "escape" }
		for at = 1, 4 do
			keys[`secondary-{at}`] = { top = at }
		end
		return ui.column {
			grow = true, align = "center", style = { padding = { 24, 40 } },
			ui.column {
				class = "cast", width = mode.width, gap = "none", outside = { msg = "outside" },
				ui.row {
					class = "cast-bar", height = 58, align = "center",
					ui.icon { mode.icon, tone = "muted" },
					ui.input {
						id = "field", class = "cast-field", grow = true, value = state.text, placeholder = placeholder,
						change = "typed", submit = "enter", keys = keys, focus = true,
					},
					if state.mode == "search" and state.text == "" then top(state, app.window.platform == "macos") else nil,
					if state.mode == "agent" or state.mode == "tool" then hint("Back", "escape") else hint("Ask", "tab"),
				},
				body,
			},
		}
	end,
}
