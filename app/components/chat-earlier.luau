-- The messages of a chat from before those its view keeps, a page at a time:
-- at the top of `agent-chat`, once all it was given shows. It asks the chat
-- provider for the rows before the first one (`{ earlier = key, chat }`) and
-- draws them itself, so an answer streaming below draws none of them again.
--
-- A window draws every row of a conversation, so only the last few pages read
-- stay: further back, the newest of them goes, and a button brings it back.

type Page = { before: string, rows: { any } }

type State = {
	-- Oldest first; each ends where the next begins.
	pages: { Page },
	-- Where each page that went ended, the last one to go last.
	later: { string },
	-- What is on its way: the row before which, and which end it goes to.
	asked: { before: string, later: boolean }?,
	-- More came before the first page; nil until one arrived.
	more: boolean?,
	missing: boolean?,
	folds: { [string]: boolean },
	-- The call whose whole output shows, as `tool-group` takes it.
	output: any,
	error: string?,
}

type Props = {
	id: string?,
	chat: string,
	first: string,
	hidden: number?,
	truncated: boolean?,
	link: boolean?,
	to: string?,
}

-- The pages that stay.
local PAGES = 4

local AGENTS = { "amp", "antigravity", "claude", "codex", "copilot", "cursor", "gemini", "kimi", "muse", "opencode", "pi", "qwen" }

local chat_mark = use "chat-mark"
local chat_markdown = use "chat-markdown"
local chat_notice = use "chat-notice"
local chat_prompt = use "chat-prompt"
local thinking = use "thinking"
local tool_group = use "tool-group"

local function row_element(row: any, state: State, props: Props): any
	local open = state.folds[row.key] == true
	if row.type == "user" then
		return chat_prompt { key = row.key, text = row.text, files = row.files, guest = row.guest, auto = row.auto, context = row.context == true }
	elseif row.type == "answer" then
		return ui.column { key = row.key, chat_markdown { text = row.text, link = props.link and "link" } }
	elseif row.type == "thought" then
		local label = if row.gist ~= "" then row.gist else "Thought"
		return ui.column { key = row.key, thinking { label = label, open = open, text = row.text, msg = { fold = row.key } } }
	elseif row.type == "tools" then
		return ui.column { key = row.key, tool_group { group = row, open = open, inspect = true, output = state.output, msg = { fold = row.key } } }
	elseif row.type == "notice" or row.type == "handoff" then
		local icon = if row.to == nil then nil elseif table.find(AGENTS, row.to) then `agent-{row.to}` else "bot"
		return chat_notice { key = row.key, row = row, icon = icon, open = open }
	elseif row.type == "turn" or row.type == "image" then
		return chat_mark { row = row }
	end
	return nil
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
local function clip(state: State, first: string): State
	local newest = state.pages[#state.pages]
	local over = newest ~= nil and place(newest.before) > place(first)
	-- The first of these is the newest.
	if not over and (state.later[1] == nil or place(state.later[1]) <= place(first)) then
		return state
	end
	local clipped = table.clone(state)
	clipped.later = {}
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
			table.insert(clipped.pages, { before = before, rows = rows })
		end
	end
	if #clipped.pages == 0 then
		clipped.more, clipped.missing = nil, nil
	end
	return clipped
end

-- Where the page of rows before the first one held ends.
local function oldest(state: State, props: Props): string
	local page = state.pages[1]
	return if page then page.rows[1].key else props.first
end

-- Where the rows between those held and the conversation below end; nil when
-- there are none.
local function gap(state: State, props: Props): string?
	local newest = state.pages[#state.pages]
	if newest == nil or newest.before == props.first then
		return nil
	end
	-- Pages that went come back one by one; past them, the conversation went
	-- on and let go of rows of its own.
	return state.later[#state.later] or props.first
end

-- The first of `rows` that goes after the pages held: the one where they
-- end, or the group of calls that spans it, which then replaces the part of
-- it they have. Nil when `rows` do not reach back to them.
local function joins(state: State, rows: { any }): number?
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
local function append(state: State, before: string, rows: { any }): string?
	local newest = state.pages[#state.pages]
	if #rows == 0 then
		if newest then
			-- Nothing is left to read there: go on after it.
			newest.before = before
			state.error = "The messages between were not kept"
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
	local page: Page = { before = before, rows = {} }
	table.move(rows, from :: number, #rows, 1, page.rows)
	table.insert(state.pages, page)
	if #state.pages > PAGES then
		table.remove(state.pages, 1)
		state.more, state.missing = true, nil
	end
	return nil
end

local function prepend(state: State, before: string, rows: { any })
	if #rows > 0 then
		table.insert(state.pages, 1, { before = before, rows = rows })
	end
	if #state.pages > PAGES then
		local gone = table.remove(state.pages) :: Page
		table.insert(state.later, gone.before)
	end
end

local function button(label: string, msg: string, state: State): any
	return ui.row {
		justify = "center",
		ui.button { if state.asked then "Loading…" else label, small = true, variant = "ghost", msg = msg },
	}
end

return component {
	title = "Chat Earlier",
	category = "Data",
	icon = "history",
	description = "The messages of a long chat from before those its view keeps, read back a page at a time with Show earlier; only the last pages read stay drawn.",
	when = "The top of a chat of your own on the `chat` provider, above its view's first row; `agent-chat` draws it already.",
	props = {
		["id"] = "the instance's id, made from the chat's",
		["chat"] = "the chat's id",
		["first"] = "the key of the first row the chat's view has: those before it are asked for",
		["hidden"] = "the view's `hidden`: how many rows it left out",
		["truncated"] = "the view's `truncated`: the chat itself let go of older ones",
		["link"] = "a link clicked sends `{ msg = \"link\", url }` to the module that draws it, instead of opening",
		["to"] = "who is asked, `provider:chat` unless set",
	},
	styles = {
		[".chat-earlier"] = { gap = 14 },
	},
	example = { id = "example", chat = "demo", first = "e61", hidden = 60 },

	-- What was read is asked for again, not kept over launches.
	init = function(): State
		return { pages = {}, later = {}, folds = {} }
	end,

	update = function(state: State, msg: any, props: Props): (any, any)
		state = clip(state, props.first)
		local function ask(before: string, later: boolean): (any, any)
			if state.asked then
				return state, nil
			end
			state.asked = { before = before, later = later }
			state.error = nil
			local request = { earlier = before, chat = props.chat, id = { earlier = before } }
			return state, { { to = props.to or "provider:chat", msg = request } }
		end
		if msg == "earlier" then
			return ask(oldest(state, props), false)
		elseif msg == "later" then
			local before = gap(state, props)
			if before then
				return ask(before, true)
			end
		elseif type(msg) ~= "table" then
			return nil
		elseif msg.fold then
			state.folds[msg.fold] = not state.folds[msg.fold]
		elseif msg.close_output then
			state.output = nil
		elseif msg.inspect then
			local page = msg.page or 0
			state.output = { key = msg.inspect, page = page, fetch = msg.fetch == true }
			if msg.fetch then
				local request = { tool_output = msg.inspect, page = page, chat = props.chat, id = { output = msg.inspect, page = page } }
				return state, { { to = props.to or "provider:chat", msg = request } }
			end
		elseif type(msg.reply) == "table" and msg.reply.output then
			local output = state.output
			-- Refused, as when the chat let go of it since, the end of it
			-- that came with the row still shows.
			if msg.ok and output and output.key == msg.reply.output and output.page == msg.reply.page then
				output.text, output.more = msg.text, msg.more
			end
		elseif msg.msg == "link" then
			return state, { { to = "parent", msg = { msg = "link", url = msg.url } } }
		elseif type(msg.reply) == "table" and msg.reply.earlier then
			local asked = state.asked
			if asked == nil or asked.before ~= msg.reply.earlier then
				return state
			end
			state.asked = nil
			if not msg.ok then
				state.error = msg.error
				return state
			end
			if asked.later then
				local missing = gap(state, props)
				if missing == nil then
					-- The view has come to have all that was between.
					return state
				end
				local rows = until_row(msg.rows, props.first)
				if #rows == 0 and #msg.rows > 0 then
					-- It has these, and not all of those before them.
					return ask(missing, true)
				end
				local before = if place(asked.before) > place(props.first) then props.first else asked.before
				local rest = append(state, before, rows)
				if rest then
					return ask(rest, true)
				end
			else
				prepend(state, asked.before, msg.rows)
				state.more, state.missing = msg.more, msg.missing
			end
			-- The view may have come to have them since they were asked for.
			state = clip(state, props.first)
		else
			return nil
		end
		return state
	end,

	build = function(props: Props, state: State): any
		state = clip(state, props.first)
		local children: { any } = {}
		local more = state.more
		if more == nil then
			more = (props.hidden or 0) > 0 or props.truncated == true
		end
		if more then
			local label = if state.more == nil and (props.hidden or 0) > 0 then `Show earlier ({props.hidden})` else "Show earlier"
			table.insert(children, button(label, "earlier", state))
		elseif state.missing then
			table.insert(children, ui.row { justify = "center", ui.text { "Earlier messages were not kept", size = "small", tone = "muted" } })
		end
		if state.error then
			table.insert(children, ui.row { justify = "center", ui.text { state.error, size = "small", tone = "danger", wrap = true } })
		end
		for _, page in state.pages do
			for _, row in page.rows do
				local element = row_element(row, state, props)
				if element then
					table.insert(children, element)
				end
			end
		end
		if gap(state, props) then
			table.insert(children, button("Show the messages between", "later", state))
		end
		-- In a scroll box, which would squeeze it to nothing otherwise.
		return ui.column { class = "chat-earlier", shrink = false, table.unpack(children) }
	end,
}
