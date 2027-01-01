-- The crew on Simple's Home: a face for each chat the user keeps to look after
-- one thing, and New agent, whose words start a chat that proposes one.
--
-- This mod keeps the crew. The card over the message box (`crew-card`) and the
-- page in Settings (`crew-settings`) hear it from this one and send back what
-- the user picks. All three are `guarded`, so no other plugin adds, changes or
-- removes one with what the user allowed Crew. A chat's agent proposes itself
-- with `propose_crew`, and only a click on the card adds it.

local crew_draft: any = use "crew-draft"
local crew_face = use "crew-face"
local example_field = use "example-field"
local menu = use "menu"

type Member = { chat: string, window: number, name: string, about: string, color: string, round: string, pixel: string, line: string, eyes: string }

type State = {
	members: { Member },
	-- What agents proposed, until the user answers.
	proposed: { Member },
	-- How every face is drawn; nil until the user picked one.
	look: string?,
	-- Why the last proposal was not taken, and what the user was refused.
	problem: string?,
	refused: string?,
	-- An agent asked how to draw a face.
	how: boolean,
	adding: boolean,
	-- The plugin was just turned on: the field waits for a click, as the user
	-- may be typing elsewhere.
	greeted: boolean?,
	menu: string?,
	-- The `n` to count the next `simple/open` from.
	heard: number,
}

local MOST = 12
local LOOKS = { "line", "round", "pixel" }
local TILE = 104
local FACE = 60

local SAYS: { [string]: string } = { asks = "Needs a reply", working = "Working", done = "Has something new", idle = "Resting" }

local function find(list: { Member }, chat: any): number?
	for index, member in list do
		if member.chat == chat then
			return index
		end
	end
	return nil
end

local function remove(list: { Member }, chat: any): boolean
	local at = find(list, chat)
	if at then
		table.remove(list, at)
	end
	return at ~= nil
end

-- Tells the card and the page in Settings, and does `also`.
local function said(state: State, also: any?): { any }
	local crew = { look = state.look or LOOKS[1], picked = state.look ~= nil, members = state.members, proposed = state.proposed }
	return { { to = "crew-card", msg = { crew = crew } }, { to = "crew-settings", msg = { crew = crew } }, also }
end

-- A chat of the crew is never deleted for its age.
local function keep(chat: string, on: boolean): any
	return { to = "app:keep-chat", msg = { chat = chat, on = on, reply = "kept" } }
end

local function leave(state: State, chat: any): { any }?
	local proposed = remove(state.proposed, chat)
	if remove(state.members, chat) then
		return said(state, keep(chat, false))
	end
	return if proposed then said(state) else nil
end

local function propose(state: State, value: string): { any }?
	local window, chat, text = string.match(value, "^%s*(%d+):(%S+)%s+(.+)$")
	if not window then
		state.problem = "start with the chat's `id`, as `3:ab12`, then a space and the JSON"
		return nil
	end
	local read = crew_draft { text = text, chat = chat, window = tonumber(window) }
	state.problem = read.problem
	if not read.member then
		return nil
	end
	if not find(state.members, chat) and #state.members >= MOST then
		state.problem = `{MOST} are in the crew already: one has to leave first`
		return nil
	end
	state.how = false
	remove(state.proposed, chat)
	if #state.proposed >= MOST then
		table.remove(state.proposed, 1)
	end
	table.insert(state.proposed, read.member)
	return said(state)
end

-- The user's yes. One already there is drawn anew, in its place.
local function join(state: State, chat: any, look: any): { any }?
	local at = find(state.proposed, chat)
	local there = find(state.members, chat)
	if not at or (not there and #state.members >= MOST) then
		return nil
	end
	local member = table.remove(state.proposed, at) :: Member
	if there then
		state.members[there] = member
	else
		table.insert(state.members, member)
	end
	state.look = if table.find(LOOKS, look) then look else state.look
	return said(state, keep(chat, true))
end

local function id_of(member: Member): string
	return `{member.window}:{member.chat}`
end

-- What an agent is told: never the drawings.
local function tells(state: State): any
	local function list(of: { Member }): { any }
		local out = {}
		for _, one in of do
			table.insert(out, { id = id_of(one), name = one.name, about = one.about, color = one.color })
		end
		return out
	end
	return {
		look = state.look or LOOKS[1],
		members = list(state.members),
		proposed = list(state.proposed),
		problem = state.problem,
		how = if state.how then crew_draft({ how = true }).how else nil,
	}
end

local function question(state: State, _: any, _: string, value: string?): (string?, string?)
	for _, member in state.members do
		if id_of(member) == value then
			return `Take {member.name} off your crew?`, "Take Off"
		end
	end
	return nil, nil
end

-- How each one's chat stands. The list of chats says so without a permission.
local function standing(state: State, chats: { any }?): { [string]: string }
	local stands: { [string]: string } = {}
	for _, chat in chats or {} do
		if not find(state.members, chat.id) then
			continue
		end
		if chat.waiting then
			stands[chat.id] = "asks"
		elseif chat.status == "live" and chat.view and chat.view.status == "working" then
			stands[chat.id] = "working"
		elseif chat.unread then
			stands[chat.id] = "done"
		end
	end
	return stands
end

local function tile(member: Member, look: string, stands: string): Element
	local asks = stands == "asks"
	return ui.column {
		class = "crew-tile",
		state = if asks then "asks" else nil,
		width = TILE,
		shrink = false,
		align = "center",
		tooltip = `{member.about}\n{SAYS[stands]}`,
		accessibility_label = `{member.name}, {SAYS[stands]}`,
		msg = { open = member.chat },
		context = { menu = member.chat },
		ui.row {
			width = FACE,
			height = FACE,
			shrink = false,
			crew_face { face = member, look = look, state = stands, size = FACE },
			asks and ui.row { class = "crew-asks", float = { top = -5, right = -9 }, width = 18, height = 18, align = "center", justify = "center", ui.text { "?", size = "small", weight = "semibold" } },
		},
		ui.text { member.name, truncate = true, weight = if asks or stands == "done" then "semibold" else nil },
	}
end

return mod<<State>> {
	region = "home",
	title = "Crew",
	guarded = "package",
	subscribe = { "app/turned-on", "simple/chats", "shell/closed-chat", "shell/deleted-chats" },

	agents = {
		commands = {
			{ name = "how_to_propose", about = "Read this before `propose_crew`: how to write the proposal and draw the face, as `how` in what comes back.", msg = "how" },
			{ name = "propose_crew", about = "Propose that this chat joins the user's crew: the chats they keep to look after one thing each from now on, each with a name and a face. Only when they ask for it, as in “join my crew” or “be my running coach”. A card asks them; then go on.", msg = "propose", value = "as `how_to_propose` says" },
			{ name = "leave_crew", about = "Take a chat off the user's crew. The chat stays in the list.", msg = "leave", value = "an `id` in `members`", asks = true },
			{ name = "set_crew_look", about = "Pick how every face of the crew is drawn.", msg = "look", value = "line, round or pixel" },
		},
		tells = tells,
		question = question,
	},

	styles = {
		[".crew-tile"] = { padding = { 12, 6 }, gap = 8, radius = 12 },
		[".crew-tile:hover"] = { background = "list-hover" },
		[".crew-tile:asks"] = { background = "secondary" },
		[".crew-asks"] = { background = "accent", color = "accent-foreground", radius = 9 },
		[".crew-add"] = { border = "all", border_color = "border", radius = 18 },
		[".crew-menu"] = { padding = 4, radius = 10 },
	},

	init = function(previous: any)
		local state: State = previous or {} :: any
		state.members = state.members or {}
		state.proposed = state.proposed or {}
		state.heard = state.heard or 0
		state.greeted = false
		state.how, state.adding, state.menu, state.refused = false, false, nil, nil
		local sends = said(state)
		for _, member in state.members do
			-- Again at each start: turned off, the plugin kept none. The shell
			-- answers with `shell/closed-chat` for one deleted meanwhile.
			table.insert(sends, keep(member.chat, true))
		end
		return state, sends
	end,

	update = function(state, msg)
		if msg == "add" then
			state.adding, state.refused, state.greeted = not state.adding, nil, false
			return state
		elseif msg == "close-menu" then
			state.menu = nil
			return state
		elseif msg == "how" then
			state.how = true
			return state
		elseif type(msg) ~= "table" then
			return state
		elseif msg.topic == "app/turned-on" then
			local none = #state.members == 0
			state.adding, state.greeted = none, none
			local text = if none then "Your crew lives here. Say one thing an agent should look after for you." else "Your crew is back, where you left it."
			return state, { { to = "app:show", msg = { text = text } } }
		elseif msg.topic == "simple/chats" then
			state.heard = msg.value and msg.value.heard or state.heard
		elseif msg.topic == "shell/closed-chat" then
			-- The user deleted it. Only the shell can say so.
			return state, leave(state, msg.value)
		elseif msg.topic == "shell/deleted-chats" then
			-- Tell the card and settings once for the entire sweep.
			local release = {}
			local changed = false
			for chat in msg.value do
				if remove(state.proposed, chat) then changed = true end
				if remove(state.members, chat) then table.insert(release, keep(chat, false)) end
			end
			if not changed and #release == 0 then return state end
			local sends = said(state)
			for _, request in release do table.insert(sends, request) end
			return state, sends
		elseif msg.menu then
			state.menu = msg.menu
		elseif msg.pick == "leave" then
			local chat = state.menu
			state.menu = nil
			return state, leave(state, chat)
		elseif msg.open then
			local at = find(state.members, msg.open)
			local member = at and state.members[at]
			if member then
				return state, { { to = "topic:simple/open", msg = { n = state.heard + 1, chat = member.chat, window = member.window, title = member.name } } }
			end
		elseif msg.start_from then
			-- Their words first: the chat is titled by how it starts.
			local text = `{msg.start_from}: look after this for me from now on, and join my crew.`
			return state, { { to = "app:start-chat", msg = { text = text, reply = { msg = "started", words = msg.start_from } } } }
		elseif msg.msg == "started" then
			state.adding = not msg.ok
			state.refused = if msg.ok then nil else msg.error
			-- The field let go of their words as it sent them.
			return state, if msg.ok then nil else { { to = "example-field#add", msg = { msg = "draft", value = msg.words } } }
		elseif msg.msg == "propose" then
			return state, propose(state, msg.value or "")
		elseif msg.msg == "leave" then
			return state, leave(state, string.match(msg.value or "", "^%d+:(%S+)$"))
		elseif msg.msg == "look" and table.find(LOOKS, msg.value) then
			state.look = msg.value
			return state, said(state)
		elseif msg.join then
			return state, join(state, msg.join, msg.look)
		elseif msg.refuse then
			return state, if remove(state.proposed, msg.refuse) then said(state) else nil
		end
		return state
	end,

	view = function(state, app)
		local look = state.look or LOOKS[1]
		local stands = standing(state, app.chat and app.chat.chats)
		local tiles: { any } = {}
		for _, member in state.members do
			local how = stands[member.chat] or "idle"
			local drawn: any = ui.memo(`crew-{member.chat}`, { member.name, member.about, member.color, (member :: any)[look], member.eyes, look, how }, function()
				return tile(member, look, how)
			end)
			if state.menu == member.chat then
				drawn = ui.popover {
					open = true,
					dismiss = "close-menu",
					side = "bottom",
					align = "start",
					width = 190,
					class = "crew-menu",
					content = menu { items = { { id = "leave", label = "Take Off the Crew", icon = "circle-minus" } } },
					drawn,
				}
			end
			table.insert(tiles, drawn)
		end
		local add = ui.column {
			class = "crew-tile",
			width = TILE,
			shrink = false,
			align = "center",
			msg = "add",
			accessibility_label = "New agent for your crew",
			ui.row { class = "crew-add", width = FACE, height = FACE, shrink = false, align = "center", justify = "center", ui.icon { name = "plus", tone = "muted" } },
			ui.text { "New agent", tone = "muted" },
		}
		local row
		if #tiles == 0 then
			row = ui.row { align = "center", gap = "normal", add, ui.text { "Give an agent one thing to look after for you: your trips, your money, a project.", tone = "muted", wrap = true } }
		else
			table.insert(tiles, add)
			row = ui.row { wrap = true, gap = "none", shrink = false, table.unpack(tiles) }
		end
		return ui.column {
			shrink = false,
			ui.text { "Your crew", weight = "semibold" },
			row,
			state.adding and ui.column { max_width = 480, shrink = false, example_field { id = "add", focus = not state.greeted, placeholder = "Look after my balcony plants…" } },
			state.refused and ui.text { state.refused, size = "small", tone = "warning", wrap = true },
		}
	end,
}
