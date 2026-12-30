-- An app of the activity bar, with a chat beside it or over it that the app
-- may ask for: the chat whose window it is, or chats the panel started for it
-- (and, when the app declares `tab.props.agents`, one session history per
-- named persona with a header switcher).
-- The panel is the shell's, drawn here, and the app only asks, on the topic
-- `simple/app-chat`:
--
--   { n = heard + 1, app = "<its mod>", key = props.chat_key,
--     show = "side" | "full" | false,
--     agent = "<persona id>"?,
--     context = { title?, text }?,
--     pin = { id?, icon?, label, text } | false }
--
-- `show` opens the panel beside the app or over it, or closes it; `agent`
-- switches which declared persona is active; `context` puts words in its
-- message box, as `app:suggest` does, with the app's name on them: only the
-- user sends them, and may change or take them out first. `pin` attaches a
-- live, removable context pill over the box that updates in place without
-- touching what the user typed (and without reopening a closed panel);
-- `pin = false` clears it. Only the app shown is heard, and what it asks is
-- told back on `simple/app-chat-shown`,
-- `{ heard, app, show, agent, pin, refused? }`, as each changes.
-- A window can't start an agent or prompt one: the panel's chat starts as the
-- user sends a first message, as any chat of the shell's.
--
-- A topic doesn't say who published, so the app shown gets a key in its props
-- (`chat_key`) that no other window sees, and an ask without it is refused.
-- Every window can read the topic, so a key is used once: the app gets another
-- with each ask that carried it. The shell asks for another (`rekey`) as each
-- app is shown, so one shown before holds none that works for the next.

local app_chat_agents: any = use "app-chat-agents" {}
local app_chat_head = use "app-chat-head"
local panel_chat = use "panel-chat"

type Show = "side" | "full"
type Pin = { id: string, icon: string?, label: string, text: string, by: string }
type Session = { window: number, chat: string, title: string?, seat: number? }
type Bucket = { active: string?, list: { Session }, seat: number }
type Pending = { app: string, title: string, agent: string?, seat: string, seat_n: number?, persona: any? }

type State = {
	-- The `n` of the last ask acted on: a topic keeps its last value, so a
	-- reload hears it again.
	heard: number,
	-- How the panel shows over each app it is open for.
	open: { [string]: Show },
	-- Single-chat apps (without personas): the chat the panel started, by app.
	chats: { [string]: { window: number, chat: string } },
	-- Multi-persona apps: active persona id per app, and session buckets keyed
	-- by `<app>/<persona>`.
	agent: { [string]: string },
	sessions: { [string]: Bucket },
	fresh: number,
	-- Which header popover is open ("agents", "history", "role"), if any.
	menu: string?,
	-- The words an app last handed its panel's box, numbered as given.
	context: { n: number, app: string, text: string, by: string }?,
	given: number,
	-- Live surface context pinned over the box, by app, and the pin id the
	-- user last dismissed for each app so live updates do not bring it back.
	pins: { [string]: Pin },
	dismissed: { [string]: string },
	-- A chat asked for that is not loaded yet.
	loading: string?,
	-- Why the last ask was not done, for the app.
	refused: string?,
	-- Panel chats still starting (user sent first message), by seat key: kept
	-- drawn, hidden, if the user closes the panel or switches apps/personas.
	pending: { [string]: Pending },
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

-- A key no other window can guess: math.random is seeded per run.
local function new_key(): string
	return string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
end

local cached_raw_agents: any = nil
local cached_valid_agents: { any } = {}

local function personas_of(open: any): { any }
	local raw = open and open.agents
	if not raw then
		return {}
	end
	if raw ~= cached_raw_agents then
		cached_raw_agents = raw
		cached_valid_agents = app_chat_agents.valid_agents(raw)
	end
	return cached_valid_agents
end

local function active_persona(state: State, open: any): (any?, { any })
	local personas = personas_of(open)
	if #personas == 0 then
		return nil, personas
	end
	local picked = open and state.agent[open.id]
	return app_chat_agents.find_persona(personas, picked) or personas[1], personas
end

local function bucket_of(state: State, app_id: string, persona_id: string): Bucket
	local key = app_chat_agents.bucket_key(app_id, persona_id)
	local bucket = state.sessions[key]
	if not bucket then
		state.fresh += 1
		local created: Bucket = { active = nil, list = {}, seat = state.fresh }
		state.sessions[key] = created
		return created
	end
	return bucket
end

local function session_in(bucket: Bucket?, chat_id: string?): Session?
	if not bucket or not chat_id then
		return nil
	end
	for _, session in bucket.list do
		if session.chat == chat_id then
			return session
		end
	end
	return nil
end

-- The chat the panel shows for `open`: for a persona app, the active session
-- of the active persona (or nil for a fresh session); otherwise the app's own
-- chat or the one started for it.
local function chat_of(state: State, open: any): any
	if not open then
		return nil
	end
	local persona = active_persona(state, open)
	if persona then
		local key = app_chat_agents.bucket_key(open.id, persona.id)
		local bucket = state.sessions[key]
		return session_in(bucket, bucket and bucket.active)
	end
	return open.chat or state.chats[open.id]
end

-- The app's active pinned context chip, or nil if none or dismissed by the user.
local function active_pin(state: State, id: string?): Pin?
	if not id then
		return nil
	end
	local pin = state.pins[id]
	if not pin or state.dismissed[id] == pin.id then
		return nil
	end
	return pin
end

-- What the app hears of the panel.
local function told(state: State, props: Props): any
	local open = props.open
	local app = open and open.id
	local pin = active_pin(state, app)
	local persona = active_persona(state, open)
	return {
		to = "topic:simple/app-chat-shown",
		msg = {
			heard = state.heard,
			app = app,
			show = (app and state.open[app]) or false,
			agent = if persona then persona.id else false,
			pin = if pin then pin.id else false,
			refused = state.refused,
		},
	}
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
	state.menu = nil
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
		local problem = if type(context) ~= "table" then "is not { title?, text }" else app_chat_agents.unfit(context.text, app_chat_agents.MAX_TEXT, app_chat_agents.MAX_LINES)
		if not problem and context.title ~= nil then
			problem = app_chat_agents.unfit(context.title, app_chat_agents.MAX_TITLE, 1)
			problem = if problem then `title {problem}` else nil
		end
		if problem then
			state.refused = `context {problem}`
			return {}
		end
	end
	local pin_value: Pin? = nil
	local clear_pin = false
	if ask.pin == false then
		clear_pin = true
	elseif ask.pin ~= nil then
		local parsed, problem = app_chat_agents.valid_pin(ask.pin, open.title)
		if problem then
			state.refused = `pin {problem}`
			return {}
		end
		pin_value = parsed
	end
	local pick_agent: string? = nil
	if ask.agent ~= nil then
		local personas = personas_of(open)
		if type(ask.agent) ~= "string" or not app_chat_agents.find_persona(personas, ask.agent) then
			state.refused = "agent is not one of this app's agents"
			return {}
		end
		pick_agent = ask.agent
	end
	local how = ask.show
	if how ~= nil and how ~= false and how ~= "side" and how ~= "full" then
		state.refused = "`show` is \"side\", \"full\" or false"
		return {}
	end
	-- Words for the box open the panel, as they are for the user to read.
	-- Pin-only and agent-only updates stay quiet while the panel is closed.
	if how == nil and context then
		how = state.open[open.id] or "side"
	end
	if pick_agent then
		state.agent[open.id] = pick_agent
		state.menu = nil
	end
	local sends = if how ~= nil then show(state, props, how, false) else {}
	if how == nil and pick_agent and state.open[open.id] then
		for _, msg in load(state, chat_of(state, open), false) do
			table.insert(sends, msg)
		end
	end
	if clear_pin then
		state.pins[open.id] = nil
		state.dismissed[open.id] = nil
	elseif pin_value then
		state.pins[open.id] = pin_value
		if state.dismissed[open.id] ~= pin_value.id then
			state.dismissed[open.id] = nil
		end
	end
	if context and (how or state.open[open.id]) then
		state.given += 1
		local title = if context.title then `{open.title}: {context.title}` else open.title
		state.context = { n = state.given, app = open.id, text = context.text, by = title }
	end
	return sends
end

-- Seat name and seat number for the currently shown panel chat.
local function seat_for(state: State, open: any, persona: any?, chat: any?): (string, number?)
	if not persona then
		return `app-{open.id}`, nil
	end
	local key = app_chat_agents.bucket_key(open.id, persona.id)
	local bucket = state.sessions[key]
	local n = (chat and chat.seat) or (bucket and bucket.seat) or 1
	return `app-{open.id}-{persona.id}-{n}`, n
end

-- The panel's chat for the app `open` ({ id, title, chat? }), shown or kept
-- hidden while it starts: the same instance either way, by its seat.
local function talk(app: any, state: State, open: any, context: any, pin: Pin?, persona: any?, seat_override: string?, seat_n: number?, chat_override: any?): any
	local chat = if chat_override ~= nil then chat_override elseif seat_override then nil else chat_of(state, open)
	local seat, current_n = seat_for(state, open, persona, chat)
	if seat_override then
		seat, current_n = seat_override, seat_n
	end
	local chip = if pin
		then { id = pin.id, icon = pin.icon, label = pin.label, text = pin.text, by = pin.by, msg = { unpin = open.id, pin_id = pin.id } }
		else nil
	local simple_chat = use "simple-chat"
	return simple_chat {
		app = app,
		seat = seat,
		window = chat and chat.window,
		chat = chat and chat.chat,
		loading = chat ~= nil and state.loading == chat.chat,
		started = { started = true, app = open.id, agent = persona and persona.id, seat = seat, seat_n = current_n },
		sending = { sending = seat, app = open.id, title = open.title, agent = persona and persona.id, seat_n = current_n, persona = persona },
		link = "link",
		inside = open.title,
		inside_mod = open.id,
		persona = persona,
		-- No agent starts before the user sends: the app may have opened it.
		warm = false,
		suggested = if context and context.app == open.id then context else nil,
		pin = chip,
	}
end

return component {
	title = "App Chat",
	category = "Simple",
	icon = "panel-right",
	description = "An app of Simple's activity bar, with a chat panel beside it or over it that supports named personas, session history, pinned context chips and suggested messages.",
	when = "Simple's shell only: the shell hands it what apps ask on `simple/app-chat`.",
	props = {
		["open"] = "the app shown, one of `simple-apps`",
		["directory"] = "window titles and IDs while Window Manager is shown",
	},
	styles = {
		[".app-chat"] = { background = "secondary/50", border = "left", border_color = "border" },
		[".app-chat:full"] = { border = "none" },
	},
	example = { id = "example", open = { id = "example", title = "Deal Desk" } },

	subscribe = { "simple/app-chat" },

	init = function(previous: any, props: Props)
		local kept: any = previous or {}
		local state: State = {
			heard = kept.heard or 0,
			open = kept.open or {},
			chats = kept.chats or {},
			agent = kept.agent or {},
			sessions = kept.sessions or {},
			fresh = kept.fresh or 0,
			menu = nil,
			given = kept.given or 0,
			pins = kept.pins or {},
			dismissed = kept.dismissed or {},
			key = new_key(),
			pending = {},
		}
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
			state.menu = nil
			return state, nil
		elseif msg == "side" or msg == "full" or msg == "close" then
			sends = show(state, props, if msg == "close" then false else msg, true)
		elseif msg == "new-session" then
			local open = props.open
			local persona = active_persona(state, open)
			if open and persona then
				local bucket = bucket_of(state, open.id, persona.id)
				state.fresh += 1
				bucket.active = nil
				bucket.seat = state.fresh
				state.menu = nil
			end
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif type(msg.head_menu) == "string" then
			state.menu = if msg.head_menu ~= "" then msg.head_menu else nil
			return state, nil
		elseif type(msg.pick_agent) == "string" then
			local open = props.open
			local personas = personas_of(open)
			if open and app_chat_agents.find_persona(personas, msg.pick_agent) then
				state.agent[open.id] = msg.pick_agent
				state.menu = nil
				sends = load(state, chat_of(state, open), true)
			end
		elseif type(msg.pick_session) == "string" then
			local open = props.open
			local persona = active_persona(state, open)
			if open and persona then
				local bucket = bucket_of(state, open.id, persona.id)
				local target = session_in(bucket, msg.pick_session)
				if target then
					bucket.active = target.chat
					state.menu = nil
					sends = load(state, target, true)
				end
			end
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
		elseif type(msg.unpin) == "string" and type(msg.pin_id) == "string" then
			state.dismissed[msg.unpin] = msg.pin_id
		elseif type(msg.sending) == "string" then
			state.pending[msg.sending] = {
				app = msg.app or msg.sending,
				title = if type(msg.title) == "string" then msg.title else (msg.app or msg.sending),
				agent = msg.agent,
				seat = msg.sending,
				seat_n = msg.seat_n,
				persona = msg.persona,
			}
			return state, nil
		elseif msg.started and type(msg.app) == "string" then
			-- The first message of a chat started here: it is that app's (or persona's) from now on.
			if type(msg.seat) == "string" then
				state.pending[msg.seat] = nil
			end
			local number = tonumber(string.match(msg.cwd or "", "window%-(%d+)$") or "")
			if number then
				if type(msg.agent) == "string" then
					local bucket = bucket_of(state, msg.app, msg.agent)
					local seat_n = msg.seat_n or bucket.seat
					local still_here = bucket.active == nil and bucket.seat == seat_n
					app_chat_agents.record_session(bucket, {
						window = number,
						chat = msg.chat,
						title = app_chat_agents.first_line(msg.prompt),
						seat = seat_n,
					}, still_here)
				else
					state.chats[msg.app] = { window = number, chat = msg.chat }
				end
				-- What a window of that number was let use is not this one's.
				for _, name in { "accounts", "collections", "msgvault" } do
					table.insert(sends, { to = `provider:{name}`, msg = { revoke = `window-{number}` } })
				end
			end
		elseif type(msg.sending_failed) == "table" and type(msg.sending_failed.sending) == "string" then
			state.pending[msg.sending_failed.sending] = nil
			return state, nil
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
		local persona, personas = active_persona(state, open)
		local current_chat = if how and open then chat_of(state, open) else nil
		local chat_window = if current_chat and type(current_chat.window) == "number"
			then `window-{current_chat.window}`
			else nil
		local shown = open and ui.mount { open.id, id = "shown", props = {
			shown = true, alone = not how, chat_key = state.key, chat_window = chat_window,
			apps = directory and directory.apps, saved_uis = directory and directory.saved_uis,
		} }
		local active_seat = if how and open then (seat_for(state, open, persona, current_chat)) else nil
		-- The chats still starting that the panel doesn't show right now.
		local starting: { any } = {}
		for seat_key, item in state.pending do
			if seat_key ~= active_seat then
				table.insert(starting, talk(app or {}, state, { id = item.app, title = item.title }, nil, nil, item.persona, item.seat, item.seat_n, nil))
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
		local chat_standings: { [string]: string } = {}
		local titles: { [string]: string } = {}
		local p_standings: { [string]: string } = {}
		local sessions: { Session } = {}
		if persona then
			local wanted: { [string]: boolean } = {}
			for _, one in personas do
				local bucket = state.sessions[app_chat_agents.bucket_key(open.id, one.id)]
				for _, session in if bucket then bucket.list else {} do
					wanted[session.chat] = true
				end
			end
			if next(wanted) ~= nil then
				chat_standings, titles = app_chat_agents.chat_meta(app and app.chat and app.chat.chats, wanted, state.menu == "history")
				for _, one in personas do
					local bucket = state.sessions[app_chat_agents.bucket_key(open.id, one.id)]
					local s = app_chat_agents.persona_standing(bucket and bucket.list, chat_standings)
					if s then
						p_standings[one.id] = s
					end
				end
			end
			local bucket = state.sessions[app_chat_agents.bucket_key(open.id, persona.id)]
			sessions = if bucket then bucket.list else {}
		end
		local head = app_chat_head {
			app_title = open.title,
			full = full,
			personas = personas,
			active = persona,
			sessions = sessions,
			active_chat = current_chat and current_chat.chat,
			titles = titles,
			standings = chat_standings,
			persona_standings = p_standings,
			menu = state.menu,
		}
		local panel = ui.column {
			class = "app-chat",
			state = if full then "full" else nil,
			grow = true,
			gap = "none",
			head,
			talk(app or {}, state, open, state.context, active_pin(state, open.id), persona),
			-- What packages draw over its message box is about this chat.
			current_chat and panel_chat { id = `panel-{current_chat.chat}`, chat = current_chat.chat },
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
