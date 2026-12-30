-- What a package's sidebar or navigation asks Simple's shell for on the topic
-- `simple/open`, and what it is told on `simple/chats`. It can only ask to be
-- shown something: the shell starts, prompts and deletes chats itself.
--
-- `navigation_asks { data = true }` gives the functions; each takes the shell's
-- state, whose `heard` they keep.

-- Does an ask with the shell's own ways to show each, and returns what the
-- shell is to send: `{ n, new = true, folder? }`, a new chat, to work in that
-- worktree; `{ n, worktree = <repository> }`, to ask the user about a new one
-- there; `home`; `earlier`; or `{ n, chat, window, title? }`.
local function hear(state: any, ask: any, shell: { fresh: any, size: any, tree: any, home: any, history: any, open: any }): { any }?
	if type(ask) ~= "table" or type(ask.n) ~= "number" or ask.n == state.heard then
		return nil
	end
	state.heard = ask.n
	if ask.new or type(ask.worktree) == "string" then
		return shell.tree(state, ask, { fresh = shell.fresh, size = shell.size })
	elseif ask.home then
		return shell.home(state)
	elseif ask.earlier then
		return shell.history(state)
	elseif type(ask.chat) == "string" and type(ask.window) == "number" then
		return shell.open(state, { window = ask.window, chat = ask.chat, title = if type(ask.title) == "string" then ask.title else nil }, false)
	end
	return nil
end

-- Worktree chats have no numbered window. Use the persistent chat id in
-- a separate namespace so neither another chat nor window-0 can take its page.
local function page_key(chat: any): string
	return if chat.window and chat.window > 0 then `window-{chat.window}` else `chat-{chat.chat}`
end

-- What it needs to know of the shell: the chat shown, the worktree a new one
-- is to work in, how each of this window's began, and the `n` to count its next ask from.
local function told(state: any): any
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

local all = { hear = hear, told = told, page_key = page_key }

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
