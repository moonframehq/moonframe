-- What Simple's shell looks up of its chats and their windows. Plain
-- functions, as a component with no look: `local look: any = chat_lookup {}`.

-- What a window is, as its mod's `tab` says, if it is there.
local function kind_of(app: any, name: string): any
	for _, found in app.kinds do
		if found.kind == `mod:{name}` then
			return found
		end
	end
	return nil
end

-- Skip tabs already open in separate windows. A received UI with only
-- tabs uses the main area for them and leaves the side panel free.
local function window_tabs(list: any, out: { [string]: boolean }, primary: boolean): ({ any }, { any }?)
	local tabs: { any } = {}
	for _, tab in if type(list) == "table" then list else {} do
		if type(tab) ~= "table" or not out[`tab-{tab.id}`] then
			table.insert(tabs, tab)
		end
	end
	if primary and #tabs > 0 then
		return {}, tabs
	end
	return tabs, nil
end

-- What has this `id`, of the chats, copies or saved UIs in `app.chat`.
local function entry(list: { any }?, id: string?): any
	if not id then return nil end
	for _, one in list or {} do
		if one.id == id then
			return one
		end
	end
	return nil
end

local function window_of(app: any, number: number): any
	return kind_of(app, `window-{number}`)
end

local function record(app: any, id: string): any
	return entry(app.chat and app.chat.chats, id)
end

-- The chat provider's records by `id`, for what goes through every chat.
local function records(app: any): { [string]: any }
	local by_id = {}
	for _, chat in (app.chat and app.chat.chats) or {} do
		by_id[chat.id] = chat
	end
	return by_id
end

-- A chat's name: the user's or its session's, as in its record `live`, else how
-- it began.
local function title_of(live: any, chat: any): string
	local view = live and live.view
	return (live and live.name) or (view and view.title) or chat.title or "New chat"
end

-- What a chat is called until its session has a title.
local function first_line(text: string): string
	local line = string.match(text, "^%s*([^\n]*)") or ""
	local cut = utf8.offset(line, 61)
	return if cut and cut <= #line then string.sub(line, 1, cut - 1) .. "…" else line
end

-- The number of the window a chat's agent writes, from the folder it works in.
-- One of the app's `mods`, or on another computer the chat's place there, in
-- `moonframe/chats/<key>`: a git worktree may be called `window-3` too.
local function window_number(cwd: string?): number?
	local path = cwd or ""
	return tonumber(string.match(path, "/mods/window%-(%d+)$") or string.match(path, "/moonframe/chats/[^/]+/window%-(%d+)$") or "")
end

-- Examples whose required plugin mod is loaded (or that need none), with
-- `following` and `unread` adjusted to the kept list.
local function examples(service: any, app: any): any
	local raw = service and service.examples
	if not raw then
		return nil
	end
	local mods = app and app.mods
	local list: { any } = {}
	local unread = 0
	for _, one in raw.list or {} do
		local need = one.needs or one.mod
		if need and (not mods or table.find(mods, need) == nil) then
			continue
		end
		local copy = table.clone(one)
		table.insert(list, copy)
		if copy.unread then
			unread += 1
		end
	end
	for index, one in list do
		one.following = if #list > 1 then list[(index % #list) + 1].id else nil
	end
	return { hidden = raw.hidden or #list == 0, unread = unread, list = list }
end

-- Every chat there is: this window's, then those another of the app's
-- windows started, whose own list went with it. Those have no `n` yet.
local function all_chats(state: any, app: any): { any }
	local chats: { any } = table.clone(state.chats)
	local listed = {}
	for _, chat in state.chats do
		listed[chat.chat] = true
	end
	for _, chat in (app.chat and app.chat.chats) or {} do
		local number = window_number(chat.cwd)
		if number and chat.owner == "shell" and not listed[chat.id] then
			table.insert(chats, { window = number, chat = chat.id })
		end
	end
	return chats
end

-- Those, each as `{ id, window, title }`.
local function named(state: any, app: any): { any }
	local by_id, chats = records(app), {}
	for _, chat in all_chats(state, app) do
		table.insert(chats, { id = chat.chat, window = chat.window, title = title_of(by_id[chat.chat], chat) })
	end
	return chats
end

-- The chat shown, if it has started.
local function current(state: any): any
	for _, chat in state.chats do
		if chat.n == state.current then
			return chat
		end
	end
	return nil
end

return component {
	title = "Chat Lookup",
	category = "Simple",
	icon = "search",
	description = "The functions Simple's shell finds a chat, its name and its window with; it draws nothing.",
	when = "Simple's shell only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		if props.shows then
			return ui.text { "Finds chats and their windows", tone = "muted" }
		end
		return {
			all_chats = all_chats,
			current = current,
			entry = entry,
			examples = examples,
			first_line = first_line,
			kind_of = kind_of,
			named = named,
			record = record,
			records = records,
			title_of = title_of,
			window_number = window_number,
			window_of = window_of,
			window_tabs = window_tabs,
		}
	end,
}
