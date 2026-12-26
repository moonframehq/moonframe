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
		return ui.column { key = row.key, tool_group { group = row, open = open, msg = { fold = row.key } } }
	elseif row.type == "notice" or row.type == "handoff" then
		local icon = if row.to == nil then nil elseif table.find(AGENTS, row.to) then `agent-{row.to}` else "bot"
		return chat_notice { key = row.key, row = row, icon = icon, open = open }
	elseif row.type == "turn" or row.type == "image" then
		return chat_mark { row = row }
	end
	return nil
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

-- Puts the page before `before`, newer than those held, after them.
local function append(state: State, before: string, rows: { any })
	local newest = state.pages[#state.pages]
	local from = 1
	if #state.later > 0 then
		table.remove(state.later)
	elseif newest then
		-- Whether it reaches back to what is held.
		local meets = false
		for index, row in rows do
			if row.key == newest.before then
				from, meets = index, true
				break
			end
		end
		if not meets then
			-- Too much came between: this page is where to read from now.
			state.pages, state.more, state.missing = {}, true, nil
		end
	end
	local page: Page = { before = before, rows = {} }
	table.move(rows, from, #rows, 1, page.rows)
	if #page.rows == 0 then
		return
	end
	table.insert(state.pages, page)
	if #state.pages > PAGES then
		table.remove(state.pages, 1)
		state.more, state.missing = true, nil
	end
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
				append(state, asked.before, msg.rows)
			else
				prepend(state, asked.before, msg.rows)
				state.more, state.missing = msg.more, msg.missing
			end
		else
			return nil
		end
		return state
	end,

	build = function(props: Props, state: State): any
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
