local LIMIT = 50
type Origin = { chat: string, window: number }
type Alert = { number: number, title: string, body: string, plugin: boolean, agent: string?, at: number?, origin: Origin?, read: boolean }
type State = { alerts: { Alert }, recent: { string }, serial: number, open: boolean, heard: number?, closed: number?, pending: { n: number, number: number, chat: string }? }

local function unread(state: State): number
	local count = 0
	for _, alert in state.alerts do
		if not alert.read then count += 1 end
	end
	return count
end

-- Keep agent messages local to this mod. The header needs only the count.
local function status(state: State): any
	local count = unread(state)
	return { to = "topic:simple/header/agent-inbox", msg = {
		dot = count > 0, text = if count > 0 then `{count} unread` else nil, close = state.closed,
	} }
end

local function line(value: any, limit: number): string?
	if type(value) ~= "string" or #value > limit * 4 then return nil end
	local length = utf8.len(value)
	if not length or length > limit then return nil end
	local text = string.match(string.gsub(value, "%c", " "), "^%s*(.-)%s*$")
	return if text and text ~= "" then text else nil
end

local function post(state: State, args: any, plugin: boolean, agent: string?, origin: Origin?): string?
	if type(args) ~= "table" then return "Missing alert." end
	local title, body = line(args.title, 80), line(args.body, 500)
	if not title or not body then return "Give a title (1–80 characters) and body (1–500 characters)." end
	-- A retained topic can arrive again on launch, even after Clear read.
	local id = if plugin then line(args.id, 160) else nil
	if plugin and (not id or table.find(state.recent, id)) then return "Missing or repeated event." end
	if #state.alerts >= LIMIT then
		local oldest: number? = nil
		for index, alert in state.alerts do
			if alert.read then oldest = index end
		end
		if not oldest then return "Inbox full. Mark some alerts as read first." end
		table.remove(state.alerts, oldest)
	end
	if id then
		table.insert(state.recent, id)
		if #state.recent > LIMIT then table.remove(state.recent, 1) end
	end
	state.serial += 1
	table.insert(state.alerts, 1, {
		number = state.serial, title = title, body = body, plugin = plugin, agent = agent, origin = origin, read = false,
	})
	return nil
end

-- One clock request per accepted alert. Replies may arrive out of order.
local function stamp(state: State): any
	return { to = "provider:clock", msg = { stamp = state.serial } }
end

local function row(alert: Alert): Element
	return ui.column {
		key = tostring(alert.number), gap = "small", shrink = false,
		class = if alert.origin then "inbox-link" else "inbox-alert",
		state = if alert.read then "read" else "unread",
		msg = if alert.origin then { open = alert.number } else nil,
		tooltip = if alert.origin then "Open originating chat" else nil,
		style = { padding = 10, radius = 8 },
		ui.row {
			align = "center", gap = "small",
			ui.icon { name = if alert.plugin then "puzzle" else "bot", tone = if alert.read then "muted" else "accent" },
			ui.text { if alert.plugin then "Plugin" else alert.agent or "Agent", size = "small", weight = "medium", truncate = true },
			alert.at and ui.text { "· " .. ui.date(alert.at, { style = "short", time = true }), size = "small", tone = "muted" },
			ui.spacer(),
			if alert.read then ui.text { "Read", size = "small", tone = "muted" }
			else ui.button { "Mark read", small = true, variant = "ghost", icon = "check", msg = { read = alert.number } },
		},
		ui.row {
			align = "center",
			ui.column { grow = true, ui.text { alert.title, weight = "medium", wrap = true } },
			alert.origin and ui.icon { name = "chevron-right", size = "small", tone = "muted" },
		},
		ui.text { alert.body, wrap = true, tone = "muted" },
	}
end

return mod<<State>> {
	region = "header",
	title = "Agent Inbox",
	tab = { title = "Agent Inbox", icon = "inbox", props = { width = 380 } },
	-- Workspace.hears_from blocks other mods' direct messages before update.
	-- Plugin posts arrive through simple/inbox without an agent or chat link.
	guarded = true,
	subscribe = { "simple/header-open", "simple/inbox", "simple/chats", "shell/opened-chat", "shell/closed-chat", "shell/deleted-chats" },
	styles = {
		[".inbox-alert:unread"] = { background = "card" },
		[".inbox-link:unread"] = { background = "card" },
		[".inbox-link:hover"] = { background = "list-hover" },
	},
	agents = {
		tools = {
			{
				name = "notify",
				about = "Leave a persistent alert in Simple’s Agent Inbox when the user requests a notification or a watched event occurs. No routine progress updates.",
				takes = { title = "Short subject (80 characters max)", body = "What happened and what needs attention (500 characters max)" },
			},
		},
	},

	init = function(previous: State?)
		local state: State = previous or { alerts = {}, recent = {}, serial = 0, open = false }
		state.open = false
		state.pending = nil
		-- The header replays the saved status topic on launch.
		return state
	end,

	update = function(state, msg)
		if msg == "clear" then
			for index = #state.alerts, 1, -1 do
				if state.alerts[index].read then table.remove(state.alerts, index) end
			end
			return state
		elseif type(msg) ~= "table" then
			return state
		elseif msg.topic == "simple/header-open" then
			state.open = msg.value == "agent-inbox"
			return state
		elseif msg.topic == "simple/chats" then
			if type(msg.value) == "table" and type(msg.value.heard) == "number" then state.heard = msg.value.heard end
			return state
		elseif msg.topic == "shell/closed-chat" or msg.topic == "shell/deleted-chats" then
			local gone = if msg.topic == "shell/closed-chat" then { [msg.value] = true } else msg.value
			if state.pending and gone[state.pending.chat] then state.pending = nil end
			for _, alert in state.alerts do
				if alert.origin and gone[alert.origin.chat] then alert.origin = nil end
			end
			return state
		elseif msg.topic == "shell/opened-chat" then
			local pending, reply = state.pending, msg.value
			if not pending or type(reply) ~= "table" or reply.n ~= pending.n or reply.chat ~= pending.chat then return state end
			state.pending = nil
			for _, alert in state.alerts do
				if alert.number == pending.number and alert.origin then
					alert.read = true
					state.closed = (state.closed or 0) + 1
					return state, { status(state) }
				end
			end
			return state
		elseif msg.topic == "simple/inbox" then
			if post(state, msg.value, true, nil, nil) then return state end
			return state, { stamp(state), status(state) }
		elseif msg.tool == "notify" then
			-- Only the host identifies the chat. Never follow a link from args or a public topic.
			local problem = post(state, msg.args, false, line(msg.agent, 80), msg.origin)
			local answer = { to = "app:answer", msg = { call = msg.call, error = problem, text = if problem then nil else "Saved to Agent Inbox." } }
			if problem then return state, { answer } end
			if type(msg.at) == "number" and msg.at > 0 then
				state.alerts[1].at = msg.at
				return state, { answer, status(state) }
			end
			return state, { answer, stamp(state), status(state) }
		elseif msg.stamp and type(msg.at) == "number" then
			for _, alert in state.alerts do
				if alert.number == msg.stamp and not alert.at then
					alert.at = msg.at
					break
				end
			end
			return state
		elseif msg.open then
			for _, alert in state.alerts do
				local origin = alert.origin
				if alert.number == msg.open and origin then
					local ask = { n = (state.heard or 0) + 1, chat = origin.chat, window = origin.window, confirm = true }
					state.pending = { number = alert.number, n = ask.n, chat = origin.chat }
					return state, { { to = "topic:simple/open", msg = ask } }
				end
			end
			return state
		elseif msg.read or msg.through then
			for _, alert in state.alerts do
				if alert.number == msg.read or (msg.through and alert.number <= msg.through) then alert.read = true end
			end
		else
			return state
		end
		return state, { status(state) }
	end,

	view = function(state)
		if not state.open then return ui.row { width = 0 } end
		local count = unread(state)
		local rows: { Element } = {}
		for _, alert in state.alerts do table.insert(rows, row(alert)) end
		return ui.column {
			padding = "small", gap = "small",
			ui.row {
				align = "center",
				ui.text { "Agent Inbox", weight = "medium" },
				ui.spacer(),
				count > 0 and ui.text { `{count} unread`, tone = "accent", size = "small" },
			},
			ui.divider(),
			if #rows == 0 then ui.column {
				padding = "large", align = "center",
				ui.icon { name = "inbox", tone = "muted" },
				ui.text { "No alerts yet", weight = "medium" },
				ui.text { "Ask an agent to notify you here.", tone = "muted" },
			} else ui.column { scroll = true, max_height = 300, gap = "small", table.unpack(rows) },
			#rows > 0 and ui.row {
				count > 0 and ui.button { "Mark all read", variant = "ghost", small = true, msg = { through = state.serial } },
				ui.spacer(),
				count < #rows and ui.button { "Clear read", variant = "ghost", small = true, msg = "clear" },
			},
		}
	end,
}
