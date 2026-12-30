-- An app of the activity bar, with a chat beside it or over it that the app
-- may ask for: the chat whose window it is, or one the panel started for it.
-- The panel is the shell's, drawn here, and the app only asks, on the topic
-- `simple/app-chat`:
--
--   { n = heard + 1, app = "<its mod>", key = props.chat_key,
--     show = "side" | "full" | false, context = { title?, text }? }
--
-- `show` opens the panel beside the app or over it, or closes it; `context`
-- puts words in its message box, as `app:suggest` does, with the app's name on
-- them: only the user sends them, and may change or take them out first. Only
-- the app shown is heard, and what it asks is told back on
-- `simple/app-chat-shown`, `{ heard, app, show, refused? }`, as each changes.
-- A window can't start an agent or prompt one: the panel's chat starts as the
-- user sends a first message, as any chat of the shell's.
--
-- A topic doesn't say who published, so the app shown gets a key in its props
-- (`chat_key`) that no other window sees, and an ask without it is refused.
-- Every window can read the topic, so a key is used once: the app gets another
-- with each ask that carried it. The shell asks for another (`rekey`) as each
-- app is shown, so one shown before holds none that works for the next.

local icon_button = use "icon-button"
local panel_chat = use "panel-chat"

type Show = "side" | "full"

type State = {
	-- The `n` of the last ask acted on: a topic keeps its last value, so a
	-- reload hears it again.
	heard: number,
	-- How the panel shows over each app it is open for.
	open: { [string]: Show },
	-- The chats the panel started, by app, for an app that is no chat's window.
	chats: { [string]: { window: number, chat: string } },
	-- The words an app last handed its panel's box, numbered as given.
	context: { n: number, app: string, text: string, by: string }?,
	given: number,
	-- A chat asked for that is not loaded yet.
	loading: string?,
	-- Why the last ask was not done, for the app.
	refused: string?,
	-- Apps whose panel is starting a chat (the user sent its first message),
	-- by id, with their titles: that chat stays drawn, hidden, when the panel
	-- closes or another app shows, until it says it started, or the message
	-- would be lost.
	pending: { [string]: string },
	-- The chat the panel shows, as last told.
	over: string?,
	-- What the app shown must send as `key`: a new one each launch, never on a topic.
	key: string,
}

type Props = {
	id: string?,
	-- The app shown, one of `simple-apps`.
	open: any,
	directory: { apps: { any }, saved_uis: { any } }?,
}

-- How wide the panel beside an app starts, and the least of each.
local PANEL, LEAST = 380, 300
-- The most an app may hand the box: all of it shows as the user reads it.
local MAX_TEXT, MAX_LINES, MAX_TITLE = 2000, 40, 60
-- Characters that show as nothing or turn what is around them: an agent
-- would read what the user can't see.
local UNSEEN = { { 0x00AD, 0x00AD }, { 0x034F, 0x034F }, { 0x061C, 0x061C }, { 0x180E, 0x180E }, { 0x200B, 0x200F }, { 0x202A, 0x202E }, { 0x2060, 0x206F }, { 0xFE00, 0xFE0F }, { 0xFEFF, 0xFEFF }, { 0xE0000, 0xE007F } }

-- A key no other window can guess: math.random is seeded per run.
local function new_key(): string
	return string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
end

-- What is wrong with `text`, if anything.
local function unfit(text: any, most: number, lines: number): string?
	if type(text) ~= "string" or string.match(text, "^%s*$") then
		return "is empty"
	end
	local count = utf8.len(text)
	if not count then
		return "is not UTF-8"
	end
	local _, breaks = string.gsub(text, "\n", "")
	if count > most or breaks >= lines then
		return `can be {most} characters on {lines} lines at most`
	end
	for _, code in utf8.codes(text) do
		if code < 32 and code ~= 10 and code ~= 9 or code == 127 then
			return "holds a control character"
		end
		for _, range in UNSEEN do
			if code >= range[1] and code <= range[2] then
				return `holds U+{string.format("%04X", code)}, which the user would not see`
			end
		end
	end
	return nil
end

-- The chat the panel shows for `open`: the one whose window it is, else the
-- one it started for it.
local function chat_of(state: State, open: any): any
	return open.chat or state.chats[open.id]
end

-- What the app hears of the panel.
local function told(state: State, props: Props): any
	local app = props.open and props.open.id
	return { to = "topic:simple/app-chat-shown", msg = { heard = state.heard, app = app, show = (app and state.open[app]) or false, refused = state.refused } }
end

-- Asks for the chat shown, which may be too old to be loaded, and to `wake`
-- its agent: only when the user opened the panel, never for an app's ask, as
-- the shell does for a window's (`loading` in main.luau).
local function load(state: State, chat: any, wake: boolean): { any }
	if not chat or state.loading == chat.chat then
		return {}
	end
	state.loading = chat.chat
	return { { to = "provider:chat", msg = { open_past = chat.chat, wake = wake, id = `app-chat-past:{chat.chat}` } } }
end

-- Opens, moves or closes the panel over the app shown.
local function show(state: State, props: Props, how: Show | false, wake: boolean): { any }
	local open = props.open
	if not open then
		return {}
	end
	state.open[open.id] = how or nil
	if not how then
		state.context = if state.context and state.context.app == open.id then nil else state.context
		return {}
	end
	return load(state, chat_of(state, open), wake)
end

-- An app's ask, as the shell heard it on `simple/app-chat`.
local function asked(state: State, props: Props, ask: any): { any }
	if type(ask) ~= "table" or type(ask.n) ~= "number" or ask.n == state.heard then
		return {}
	end
	state.heard = ask.n
	state.refused = nil
	local open = props.open
	if not open or ask.app ~= open.id then
		-- Another mod, or an app no longer shown: none asks for one it isn't.
		state.refused = "only the app shown may ask for its chat"
		return {}
	end
	if ask.key ~= state.key then
		state.refused = "send `key = props.chat_key`, the key of the app shown"
		return {}
	end
	-- It was on the topic, for any window to read.
	state.key = new_key()
	local context = ask.context
	if context ~= nil then
		local problem = if type(context) ~= "table" then "is not { title?, text }" else unfit(context.text, MAX_TEXT, MAX_LINES)
		if not problem and context.title ~= nil then
			problem = unfit(context.title, MAX_TITLE, 1)
			problem = if problem then `title {problem}` else nil
		end
		if problem then
			state.refused = `context {problem}`
			return {}
		end
	end
	local how = ask.show
	if how ~= nil and how ~= false and how ~= "side" and how ~= "full" then
		state.refused = "`show` is \"side\", \"full\" or false"
		return {}
	end
	-- Words for the box open the panel, as they are for the user to read.
	if how == nil and context then
		how = state.open[open.id] or "side"
	end
	local sends = if how ~= nil then show(state, props, how, false) else {}
	if context and how then
		state.given += 1
		local title = if context.title then `{open.title}: {context.title}` else open.title
		state.context = { n = state.given, app = open.id, text = context.text, by = title }
	end
	return sends
end

-- The panel's chat for the app `open` ({ id, title, chat? }), shown or kept
-- hidden while it starts: the same instance either way, by its seat.
local function talk(app: any, state: State, open: any, context: any): any
	local chat = chat_of(state, open)
	local simple_chat = use "simple-chat"
	return simple_chat {
		app = app,
		seat = `app-{open.id}`,
		window = chat and chat.window,
		chat = chat and chat.chat,
		loading = chat ~= nil and state.loading == chat.chat,
		started = { started = true, app = open.id },
		sending = { sending = open.id, title = open.title },
		link = "link",
		inside = open.title,
		-- No agent starts before the user sends: the app may have opened it.
		warm = false,
		suggested = if context and context.app == open.id then context else nil,
	}
end

return component {
	title = "App Chat",
	category = "Simple",
	icon = "panel-right",
	description = "An app of Simple's activity bar, with a chat panel beside it or over it that the app may open and hand words to.",
	when = "Simple's shell only: the shell hands it what apps ask on `simple/app-chat`.",
	props = {
		["open"] = "the app shown, one of `simple-apps`",
		["directory"] = "window titles and IDs while Window Manager is shown",
	},
	styles = {
		[".app-chat"] = { background = "secondary/50", border = "left", border_color = "border" },
		[".app-chat:full"] = { border = "none" },
		[".app-chat-head"] = { padding = { 0, 6, 0, 12 }, gap = 4, border = "bottom", border_color = "border" },
	},
	example = { id = "example", open = { id = "example", title = "Deal Desk" } },

	subscribe = { "simple/app-chat" },

	init = function(previous: any, props: Props)
		local kept: any = previous or {}
		local state: State = { heard = kept.heard or 0, open = kept.open or {}, chats = kept.chats or {}, given = kept.given or 0, key = new_key(), pending = {} }
		local open = props.open
		local sends = if open and state.open[open.id] then load(state, chat_of(state, open), false) else {}
		table.insert(sends, told(state, props))
		local chat = if open and state.open[open.id] then chat_of(state, open) else nil
		if chat and chat.chat == kept.over then
			state.over = kept.over
		elseif kept.over then
			-- The topic keeps what the last launch said.
			table.insert(sends, { to = "parent", msg = { panel_chat = false } })
		end
		return state, sends
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local sends: { any } = {}
		if msg == "rekey" then
			state.key = new_key()
			return state, nil
		elseif msg == "side" or msg == "full" or msg == "close" then
			sends = show(state, props, if msg == "close" then false else msg, true)
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif type(msg.panel_chat) == "string" then
			-- One that goes may say so after the next has come.
			if msg.shown then
				state.over = msg.panel_chat
			elseif state.over == msg.panel_chat then
				state.over = nil
			end
			return state, { { to = "parent", msg = { panel_chat = state.over or false } } }
		elseif msg.topic == "simple/app-chat" then
			sends = asked(state, props, msg.value)
		elseif type(msg.sending) == "string" then
			state.pending[msg.sending] = if type(msg.title) == "string" then msg.title else msg.sending
			return state, nil
		elseif msg.started and type(msg.app) == "string" then
			-- The first message of a chat started here: it is that app's from now on.
			state.pending[msg.app] = nil
			local number = tonumber(string.match(msg.cwd or "", "window%-(%d+)$") or "")
			if number then
				state.chats[msg.app] = { window = number, chat = msg.chat }
				-- What a window of that number was let use is not this one's.
				for _, name in { "accounts", "msgvault" } do
					table.insert(sends, { to = `provider:{name}`, msg = { revoke = `window-{number}` } })
				end
			end
		elseif msg.msg == "link" then
			return state, { { to = "parent", msg = msg } }
		elseif type(msg.reply) == "string" and string.match(msg.reply, "^app%-chat%-past:") then
			if state.loading and msg.reply == `app-chat-past:{state.loading}` then
				state.loading = nil
				state.refused = if msg.ok then nil else msg.error
			end
		else
			return nil, nil
		end
		table.insert(sends, told(state, props))
		return state, sends
	end,

	-- `app` is read here, not handed down as a prop: it changes with every word
	-- an answer streams, and the frame would be drawn again for each.
	build = function(props: Props, state: State, app: any)
		local open = props.open
		local how = open and state.open[open.id]
		local directory = props.directory
		local shown = open and ui.mount { open.id, id = "shown", props = {
			shown = true, alone = not how, chat_key = state.key,
			apps = directory and directory.apps, saved_uis = directory and directory.saved_uis,
		} }
		-- The chats still starting that the panel doesn't show.
		local starting: { any } = {}
		for id, title in state.pending do
			if not (how and open and id == open.id) then
				table.insert(starting, talk(app or {}, state, { id = id, title = title }, nil))
			end
		end
		local hidden = ui.pane { visible = false, size = 0, gap = "none", table.unpack(starting) }
		if not how then
			if #starting == 0 then
				return shown or ui.column { grow = true }
			end
			return ui.hsplit { id = "app-chat-split", ui.pane { gap = "none", shown or ui.column { grow = true } }, hidden }
		end
		local full = how == "full"
		local chat = chat_of(state, open)
		local head = ui.row {
			class = "app-chat-head",
			height = 36,
			shrink = false,
			align = "center",
			ui.icon { name = "message-circle", tone = "muted" },
			ui.text { "Chat", size = "small", weight = "medium" },
			ui.spacer(),
			if full
				then ui.button { `Back to {open.title}`, small = true, variant = "ghost", icon = "arrow-left", msg = "side" }
				else icon_button { icon = "maximize-2", size = "small", tooltip = "Expand over the app", msg = "full" },
			icon_button { icon = "x", size = "small", tooltip = "Close the chat", msg = "close" },
		}
		local panel = ui.column {
			class = "app-chat",
			state = if full then "full" else nil,
			grow = true,
			gap = "none",
			head,
			talk(app or {}, state, open, state.context),
			-- What packages draw over its message box is about this chat.
			chat and panel_chat { id = `panel-{chat.chat}`, chat = chat.chat },
		}
		-- The app stays drawn under the panel over it, so it keeps where it was.
		return ui.hsplit {
			id = "app-chat-split",
			ui.pane { min = LEAST, visible = not full, gap = "none", shown },
			if full
				then ui.pane { min = LEAST, gap = "none", panel }
				else ui.pane { size = PANEL, reset = PANEL, min = LEAST, max = 640, fixed = true, gap = "none", panel },
			hidden,
		}
	end,
}
