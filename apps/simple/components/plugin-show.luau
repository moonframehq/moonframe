-- Goes to where a plugin is, for Simple's shell, as the plugin asks with
-- `app:show`: Home, its app, its tab of the panel, the sidebar or its icon in
-- the header. The app lets one ask only as the user turns it on, or clicks in
-- it. A note (components/plugin-note) then says what opened, with a way back
-- to what the user was in.
--
-- `plugin_show { data = true }` gives the functions, on the shell's state:
-- `note` is what the note says, `front` the plugin whose tab was asked for (and
-- `at`, the chat it was asked in: others keep the tab they show),
-- and `plain` has Home show the plugins though a saved UI is the user's Home.
-- `place` and `back` are for components/simple-trail too.

-- What the shell lends: its own ways to leave what shows, and to open a chat.
type Shell = {
	fresh: (any) -> (),
	open: (any, any, boolean) -> { any },
	home: { width: number, height: number },
	chat: { width: number, height: number },
	sidebar: number,
	panel: number,
}

-- What of the shell's state says which chat, app or page the user is in.
local PLACE = { "app", "from", "home", "plain", "history", "place", "ideas_open", "current", "copy", "example", "opened", "seed", "folder" }
-- And what shows beside it. `fronted` is which request brought a tab forward.
local BESIDE = { "sidebar", "panel", "front", "fronted" }

local function place(state: any): any
	local now = {}
	for _, keys in { PLACE, BESIDE } do
		for _, key in keys do
			now[key] = state[key]
		end
	end
	return now
end

local function same(one: any, other: any): boolean
	for _, key in PLACE do
		if (one[key] or false) ~= (other[key] or false) then
			return false
		end
	end
	return true
end

-- The same place, with the same beside it.
local function unmoved(one: any, other: any): boolean
	for _, key in { "sidebar", "panel", "fronted" } do
		if (one[key] or false) ~= (other[key] or false) then
			return false
		end
	end
	return same(one, other)
end

-- Leaves Home, an app or Earlier Chats for the chat, or a new one.
local function to_chat(state: any, shell: Shell)
	if state.home then
		shell.fresh(state)
	end
	state.app, state.history, state.roomy = nil, false, true
end

local function grow(size: { width: number, height: number }, more: number?): any
	return { to = "app:grow", msg = { width = size.width + (more or 0), height = size.height } }
end

-- Goes where `ask.region` shows; what it opened, in a few words, and the sends.
local function go(state: any, ask: any, shell: Shell): (string?, { any })
	local region, chat = ask.region, shell.chat
	if region == "home" then
		shell.fresh(state)
		state.home, state.plain, state.history, state.roomy = true, true, false, true
		return "Opened Home", { grow(shell.home) }
	elseif region == "activity" then
		state.app, state.from, state.history = ask.mod, nil, false
		state.seen[ask.mod] = true
		return `Opened {ask.title}`, { grow(chat, 48), { to = "app-chat#app-chat", msg = "rekey" } }
	elseif region == "right" then
		to_chat(state, shell)
		state.panel = true
		state.fronts = (state.fronts or 0) + 1
		state.front, state.fronted = { n = state.fronts, mod = ask.mod, at = state.current }, state.fronts
		return "Opened the panel", { grow(chat, 48 + (if state.sidebar then shell.sidebar else 0) + shell.panel) }
	elseif region == "sidebar" then
		to_chat(state, shell)
		state.sidebar = true
		return "Opened the sidebar", { grow(chat, 48 + shell.sidebar) }
	elseif region == "header" then
		state.app = nil
		return "Opened from the header", {}
	end
	-- What shows with every chat, or in the status line, takes the user nowhere:
	-- it is there once the window is no launcher.
	return nil, { grow(chat) }
end

-- The plugin asks to be shown.
local function show(state: any, ask: any, shell: Shell): { any }
	local before = place(state)
	local opened, sends = go(state, ask, shell)
	-- A click with nothing to say needs no note.
	local said, header = ask.turned_on or ask.text ~= nil, ask.region == "header"
	state.note = nil
	if not said and not header then
		return sends
	end
	local now = place(state)
	state.notes = (state.notes or 0) + 1
	state.note = {
		n = state.notes,
		title = if ask.turned_on then `{ask.title} is on` else ask.title,
		said = said,
		opened = opened,
		text = ask.text,
		-- Its panel opens once the bar is drawn, which an app hides.
		header = if header then ask.mod else nil,
		-- Clear of the message box, where a chat shows.
		place = if ask.region == "home" or ask.region == "activity" then "bottom-end" else "top",
		at = now,
		back = if unmoved(before, now) then nil else before,
		to_chat = before.current ~= nil and not same(before, now),
	}
	return sends
end

-- Back to where the user was.
local function back(state: any, was: any, shell: Shell): { any }
	-- Only what is beside the chat changed: it stays as it is.
	local stayed = same(was, state)
	for _, key in BESIDE do
		state[key] = was[key]
	end
	if stayed then
		return {}
	end
	shell.fresh(state)
	local sends: { any } = {}
	for _, chat in state.chats do
		if chat.n == was.current then
			sends = shell.open(state, chat, true)
		end
	end
	for _, key in PLACE do
		-- The chat may have been deleted meanwhile.
		if key ~= "current" then
			state[key] = was[key]
		end
	end
	-- The app before it holds no key that works for this one (app-chat).
	if state.app then
		table.insert(sends, { to = "app-chat#app-chat", msg = "rekey" })
	end
	if was.copy or was.example then
		local kind = if was.copy then "copy" else "example"
		table.insert(sends, { to = "provider:chat", msg = { [`show_{kind}`] = was[kind] } })
	end
	return sends
end

-- What the note's buttons send, and `landed` as one in the header is drawn.
local function heard(state: any, msg: string, shell: Shell): { any }?
	local note = state.note
	if not note then
		return nil
	end
	if msg == "landed" then
		return if note.header then { { to = "header-plugins#plugins", msg = { show = note.header } } } else nil
	end
	state.note = nil
	return if msg == "back" and note.back then back(state, note.back, shell) else nil
end

-- Once the user is elsewhere the note is about nothing.
local function tidy(state: any)
	if state.note and not unmoved(state.note.at, state) then
		state.note = nil
	end
end

-- Another tab of the panel was asked for since: it is the one in front.
local function yield(state: any)
	state.front, state.fronted = nil, nil
end

local all = { BESIDE = BESIDE, place = place, back = back, show = show, heard = heard, tidy = tidy, yield = yield }

return component {
	title = "Plugin Show",
	category = "Simple",
	icon = "map-pin",
	description = "Goes to where a plugin is, and back; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "Goes to where a plugin is", tone = "muted" }
	end,
}
