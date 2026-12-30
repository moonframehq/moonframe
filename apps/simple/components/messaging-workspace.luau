-- One instance per stable parent and id. Local conversations live in saved
-- component state. A backend is a separate, controlled session, with only
-- a mode marker saved. See apps/simple/messaging.md for the event contract.
local feed = use "messaging-feed"
local sidebar = use "messaging-sidebar"
local model: any = use "messaging-model" {}

type Room = {
	id: string, name: string, kind: string, topic: string?, unread: number?, presence: string?,
	messages: { any }?,
}
type Backend = {
	account: string, online: boolean?, actions: { [string]: boolean }?,
	rooms: { Room }, status: string?,
}
type Props = { id: string, title: string?, mode: string?, rooms: { Room }?, backend: Backend? }

-- Instance-private Luau, outside the saved state. Replace the entire cache
-- on refresh. Never reuse a draft or a control after an account switch.
local live: any
local loaded: any
local projected: any
local problem: string?
local generation = 0

local function init(previous: any, props: Props): any
	if previous and (previous.connected or previous.rooms) then
		previous.narrow, previous.tooLong = nil, nil
		if previous.rooms then previous.badges = previous.badges or 0 end
		return previous
	end
	if props.backend ~= nil then return { connected = true } end
	local relay = props.mode == "relay"
	local defaults = if relay then { { id = "notes", name = "Saved messages", kind = "dm" } }
		else { { id = "general", name = "general", kind = "channel" } }
	local seed, err = model.snapshot(if props.rooms == nil then defaults else props.rooms, relay, false)
	if err then return { error = err } end
	local state = model.session()
	state.rooms, state.total, state.relay = seed.rooms, seed.total, relay
	state.selected = state.rooms[1] and state.rooms[1].id
	return state
end

local function context(state: any, props: Props): (any, any)
	local relay = props.mode == "relay"
	if props.mode ~= nil and not relay and props.mode ~= "chorus" then return nil, "Choose chorus or relay." end
	if state.error and not state.rooms then return nil, state.error end
	if (state.connected == true) ~= (props.backend ~= nil) or (not state.connected and relay ~= state.relay) then
		return nil, "Choose a new workspace id to change messaging modes."
	end
	local ctx: any = { data = state, relay = relay, connected = state.connected == true }
	local session = state
	if state.connected then
		local backend: any = props.backend
		if type(backend) ~= "table" or type(backend.account) ~= "string" or #backend.account > 128
			or not string.find(backend.account, "%S") or props.rooms ~= nil then
			return nil, "Provide an account and rooms inside backend only."
		end
		if not live or live.account ~= backend.account or live.relay ~= relay then
			generation += 1
			live = model.session()
			live.account, live.relay, live.epoch = backend.account, relay, generation
			loaded = nil
		end
		if loaded ~= backend then
			loaded = backend
			projected, problem = model.snapshot(backend.rooms, relay, true)
			if projected then model.refresh(live, projected) end
		end
		if problem then return nil, problem end
		session = live
		ctx.data, ctx.online = projected, backend.online == true
		ctx.actions = if type(backend.actions) == "table" then backend.actions else {}
		if not session.selected and projected.rooms[1] then session.selected = projected.rooms[1].id end
	end
	ctx.room = model.find(ctx.data.rooms, session.selected)
	if ctx.room and session.root then
		local parent = model.find(ctx.room.messages, session.root)
		if parent and not parent.reply_to then ctx.parent = parent end
	end
	return ctx, session
end

local function update(state: any, msg: any, props: Props)
	local ctx, session = context(state, props)
	if not ctx then return state end
	local event = model.change(session, ctx, msg)
	if not ctx.connected then return state end
	generation = session.epoch
	if not event then return state end
	event.account, event.workspace = session.account, props.id
	return state, { { to = "parent", msg = { messaging = event } } }
end

local function build(props: Props, state: any, app: any): Element
	local ctx, session = context(state, props)
	if not ctx then return ui.text { session, tone = "danger", wrap = true } end
	ctx.kit = app ~= nil and app.capabilities ~= nil and app.capabilities.messaging == true
	local title = props.title or (if ctx.relay then "Relay" else "Chorus")
	local inbox = session.narrow and (session.inbox or not ctx.room)
	local status = if not ctx.connected then "Local only" elseif not ctx.online then "Offline"
		elseif not model.allowed(ctx, "send") then "Read-only snapshot" else "Provider snapshot"
	local note = props.backend and props.backend.status
	return ui.row {
		grow = true, gap = "none", align = "stretch",
		ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measure = true } },
		(not session.narrow or inbox) and sidebar { ctx = ctx, session = session, title = title },
		not inbox and ui.column {
			grow = true, gap = "none",
			(session.narrow or ctx.connected) and ui.row {
				align = "center", shrink = false, class = "messaging-status",
				session.narrow and ui.button { "Conversations", icon = "chevron-left", small = true, variant = "ghost", msg = { inbox = true } },
				ui.text { status, tone = "muted", size = "small" },
				type(note) == "string" and #note <= 240 and ui.text { note, size = "small", truncate = true },
			},
			feed { ctx = ctx, session = session },
		},
	}
end

return component<<Props>> {
	title = "Messaging Workspace",
	category = "Simple",
	icon = "messages-square",
	description = "Team channels and direct messages with contacts, threads, reactions, search and private drafts.",
	when = "Use chorus for channels and DMs or relay for direct messages. Local by default. A trusted parent can opt into snapshots and tagged action requests.",
	props = {
		id = "Stable instance id. Use a separate id for each local workspace and connected mode.",
		title = "Optional sidebar heading",
		mode = "chorus (default) or relay",
		rooms = "Local seed only. List of { id, kind = channel or dm, name, topic?, presence?, unread?, messages? }. Each message has id, text, author?, mine?, time?, reply_to?, reactions?.",
		backend = "Explicit controlled mode instead of local rooms. Supply { account, rooms, online?, actions?, status? }. Read-only by default. See apps/simple/messaging.md.",
	},
	example = {
		id = "work", title = "Studio", rooms = {
			{ id = "design", kind = "channel", name = "design", topic = "Critique & reviews",
				messages = { { id = "m1", author = "Jo", text = "Which layout reads best at phone width?" } } },
			{ id = "jo", kind = "dm", name = "Jo", unread = 1,
				messages = { { id = "a", text = "I left notes on the first draft." } } },
		},
	},
	styles = {
		[".messaging-sidebar"] = { padding = 12, gap = 10, background = "sidebar", border = "right", border_color = "border" },
		[".messaging-find"] = { padding = { 8, 12 }, gap = 8 },
		[".messaging-compose"] = { padding = 12 },
		[".messaging-direct"] = { padding = { 0, 12, 4, 12 } },
		[".messaging-status"] = { padding = { 6, 12 }, gap = 8, border = "bottom", border_color = "border" },
	},
	guarded = "alone",
	init = init,
	update = update,
	build = build,
}
