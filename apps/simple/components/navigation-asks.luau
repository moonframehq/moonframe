-- What a package's sidebar or navigation asks Simple's shell for on the topic
-- `simple/open`, and what it is told on `simple/chats`. It can only ask to be
-- shown something: the shell starts, prompts and deletes chats itself.
--
-- `navigation_asks { data = true }` gives the functions; each takes the shell's
-- state, whose `heard` they keep.

-- A pending link belongs to the view it was clicked in. A later choice
-- wins, even if the user returns to that view before the reply arrives.
local destination = { "history", "place", "app", "current", "home", "opened", "copy", "example", "tools" }

-- Does an ask with the shell's own ways to show each, and returns what the
-- shell is to send: `{ n, new = true, folder? }`, a new chat, to work in that
-- worktree; `{ n, worktree = <repository> }`, to ask the user about a new one
-- there; `home`; `earlier`; or `{ n, chat, window, title? }`.
local function hear(state: any, ask: any, shell: { fresh: any, size: any, tree: any, home: any, history: any, open: any }): { any }?
	if type(ask) ~= "table" or type(ask.n) ~= "number" or ask.n == state.heard then
		return nil
	end
	state.heard = ask.n
	state.opening = nil
	if ask.new or type(ask.worktree) == "string" then
		return shell.tree(state, ask, { fresh = shell.fresh, size = shell.size })
	elseif ask.home then
		return shell.home(state)
	elseif ask.earlier then
		return shell.history(state)
	elseif type(ask.chat) == "string" and type(ask.window) == "number" then
		-- A saved link can outlive the chat. Load it before changing focus.
		if ask.confirm == true then
			local reply = `open-link:{ask.n}:{ask.chat}`
			local source = {}
			for _, key in destination do source[key] = state[key] end
			state.opening = { id = reply, chat = ask.chat, window = ask.window, source = source }
			return { { to = "provider:chat", msg = { open_past = ask.chat, wake = false, id = reply } } }
		end
		return shell.open(state, { window = ask.window, chat = ask.chat, title = if type(ask.title) == "string" then ask.title else nil }, false)
	end
	return nil
end

local function loaded(state: any, msg: any, open: any): { any }?
	local link = state.opening
	if not link or link.id ~= msg.reply then return nil end
	state.opening = nil
	if msg.gone then
		return { { to = "topic:shell/closed-chat", msg = link.chat } }
	end
	if not msg.ok or msg.chat ~= link.chat then
		state.refused = msg.error
		return nil
	end
	local sends = open(state, link, false, true)
	table.insert(sends, { to = "topic:shell/opened-chat", msg = { n = state.heard, chat = link.chat } })
	return sends
end

-- Worktree chats have no numbered window. Use the persistent chat id in
-- a separate namespace so neither another chat nor window-0 can take its page.
local function page_key(chat: any): string
	return if chat.window and chat.window > 0 then `window-{chat.window}` else `chat-{chat.chat}`
end

-- What it needs to know of the shell: the chat shown, the worktree a new one
-- is to work in, how each of this window's began, and the `n` to count its next ask from.
local function told(state: any): any
	if state.opening then
		for _, key in destination do
			if state.opening.source[key] ~= state[key] then
				state.opening = nil
				break
			end
		end
	end
	local titles = {}
	local showing, window = nil, nil
	for _, chat in state.chats do
		titles[chat.chat] = chat.title
		if chat.n == state.current then
			showing, window = chat.chat, page_key(chat)
		end
	end
	return { to = "topic:simple/chats", msg = { current = showing, window = window, folder = state.folder and state.folder.path, titles = titles, heard = state.heard } }
end

local function deleted(state: any, chats: { string }): { any }
	-- A full retention batch exceeds the message limit for one action.
	local gone: { [string]: boolean } = {}
	for _, id in chats do gone[id] = true end
	if state.opening and gone[state.opening.chat] then state.opening = nil end
	return { { to = "topic:shell/deleted-chats", msg = gone } }
end

local all = { hear = hear, told = told, loaded = loaded, deleted = deleted, page_key = page_key }

return component {
	title = "Navigation Asks",
	category = "Simple",
	icon = "panel-left",
	description = "Shows what a sidebar or a navigation asks for, and tells it which chat shows; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "What a navigation asks for", tone = "muted" }
	end,
}
