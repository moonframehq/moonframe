-- The only data admitted to local storage or a connected view. Never copy
-- caller controls, markup, attachment paths or transport metadata.
local ROOMS, MESSAGES, BODY = 48, 360, 4096
local PRESENCE = { online = "Online", away = "Away", dnd = "Do not disturb", offline = "Offline" }
local DELIVERY = { pending = "Pending", sent = "Sent", delivered = "Delivered", read = "Read", failed = "Not delivered" }
local EMOJI = { "👍", "❤️", "🎉", "👀" }

local function label(value: any, limit: number): boolean
	return type(value) == "string" and #value <= limit and string.find(value, "%S") ~= nil
end

local function array(list: any): boolean
	if type(list) ~= "table" then return false end
	local count = 0
	for key in list do
		if type(key) ~= "number" or key % 1 ~= 0 or key < 1 or key > #list then return false end
		count += 1
	end
	return count == #list
end

local function count(value: any): number
	if type(value) ~= "number" or not (value > 0 and value < 1000000) then return 0 end
	return math.floor(value)
end

local function snapshot(rooms: any, relay: boolean, connected: boolean): (any, string?)
	if not array(rooms) or #rooms > ROOMS then return nil, `Supply a list of up to {ROOMS} conversations.` end
	local data: any = { rooms = {}, total = 0 }
	local ids: any = {}
	for _, item in rooms do
		if type(item) ~= "table" or not label(item.id, 128) or ids[item.id] or not label(item.name, 96) then
			return nil, "Each conversation needs a distinct id and a name."
		end
		if item.kind ~= "dm" and (relay or item.kind ~= "channel") then
			return nil, if relay then "Relay accepts direct messages only." else "Choose channel or dm for each conversation."
		end
		ids[item.id] = true
		local room: any = {
			id = item.id, kind = item.kind, name = item.name, unread = count(item.unread),
			topic = if label(item.topic, 240) then item.topic else nil,
			presence = if PRESENCE[item.presence] then item.presence else nil,
			messages = {}, unloaded = connected and item.messages == nil,
		}
		table.insert(data.rooms, room)
		local list = if item.messages == nil then {} else item.messages
		if not array(list) or #list + data.total > MESSAGES then
			return nil, `Supply up to {MESSAGES} messages across conversations.`
		end
		data.total += #list
		local seen: any = {}
		for _, row in list do
			if type(row) ~= "table" or not label(row.id, 128) or seen[row.id] or not label(row.text, BODY) then
				return nil, `Messages need distinct ids and text up to {BODY} bytes.`
			end
			if row.reply_to ~= nil and seen[row.reply_to] ~= "root" then
				return nil, "Replies must reference an earlier top-level message in the conversation."
			end
			seen[row.id] = if row.reply_to then "reply" else "root"
			-- Signed count saves the reader's participation without a second
			-- map. Limit reaction types to bound even a full local workspace.
			local reactions: any = {}
			if array(row.reactions) then
				for _, r in row.reactions do
					if type(r) == "table" and table.find(EMOJI, r.emoji) and count(r.count) > 0 then
						reactions[r.emoji] = count(r.count) * (if r.mine == true then -1 else 1)
					end
				end
			end
			local mine = row.mine == true
			table.insert(room.messages, {
				id = row.id, text = row.text, reply_to = row.reply_to, mine = mine,
				author = if mine then "You" elseif label(row.author, 96) then row.author
					elseif room.kind == "dm" then room.name else "Member",
				time = if label(row.time, 48) then row.time else nil,
				state = if connected and mine and DELIVERY[row.state] then row.state else nil,
				reactions = reactions,
			})
		end
	end
	return data, nil
end

local function session(): any
	return {
		query = "", find = "", filter = "all", name = "", page = 0, drafts = {},
		revision = 0, draftRevision = 0, badges = 0, epoch = 0, serial = 0,
	}
end

local function find(list: { any }, id: any): any
	for _, row in list do
		if row.id == id then return row end
	end
	return nil
end

local function draft(state: any): string
	local drafts = state.drafts[state.selected]
	return if drafts then drafts[state.root or ""] or "" else ""
end

local function setDraft(state: any, value: string)
	local drafts = state.drafts[state.selected] or {}
	local key = state.root or ""
	if (drafts[key] == nil) ~= (value == "") then state.badges += 1 end
	drafts[key] = if value == "" then nil else value
	state.drafts[state.selected] = if next(drafts) then drafts else nil
	state.draftRevision += 1
end

local function freshId(state: any, list: { any }): string
	repeat
		state.serial += 1
	until not find(list, `local-{state.serial}`)
	return `local-{state.serial}`
end

local function navigate(state: any, id: string, root: string?)
	state.selected, state.root, state.page = id, root, 0
	state.epoch += 1
	state.tooLong = nil
	state.inbox, state.picking, state.notice, state.error = false, nil, nil, nil
end

local function create(state: any)
	local name = string.match(state.name, "^%s*(.-)%s*$") or ""
	if not label(name, 96) then
		state.error = "Enter a name up to 96 bytes."
		return
	end
	if #state.rooms >= ROOMS then
		state.error = `This workspace already has {ROOMS} conversations.`
		return
	end
	for _, room in state.rooms do
		if room.kind == state.creating and string.lower(room.name) == string.lower(name) then
			state.error = "That name is already in use."
			return
		end
	end
	local id = freshId(state, state.rooms)
	table.insert(state.rooms, { id = id, kind = state.creating, name = name, messages = {}, unread = 0 })
	state.name, state.creating, state.query, state.filter, state.find = "", nil, "", "all", ""
	navigate(state, id, nil)
	state.revision += 1
end

local function allowed(ctx: any, action: string): boolean
	if not ctx.connected then return true end
	return ctx.online and ctx.actions[action] == true
end

-- Discard connected drafts for retired destinations. An unloaded room is
-- still a valid destination when its history is temporarily out of view.
local function refresh(state: any, data: any)
	for id, drafts in state.drafts do
		local room = find(data.rooms, id)
		if not room then
			state.drafts[id] = nil
			continue
		end
		if room.unloaded then continue end
		local roots: any = {}
		for _, row in room.messages do
			if not row.reply_to then roots[row.id] = true end
		end
		for key in drafts do
			if key ~= "" and not roots[key] then drafts[key] = nil end
		end
		if not next(drafts) then state.drafts[id] = nil end
	end
end

local function change(state: any, ctx: any, msg: any): any
	if type(msg) ~= "table" then return nil end
	if msg.measure and type(msg.width) == "number" then
		state.narrow = msg.width < 640
		return nil
	end
	if msg.inbox then
		state.inbox = true
	elseif msg.filter == "all" or msg.filter == "unread" or msg.filter == "drafts" then
		state.filter = msg.filter
	elseif msg.query then
		state.query = if label(msg.value, 128) then msg.value else ""
	elseif msg.find then
		state.find, state.page = if label(msg.value, 128) then msg.value else "", 0
	elseif not ctx.connected and msg.create then
		state.creating, state.name, state.error = nil, "", nil
		if msg.create == "dm" or (not ctx.relay and msg.create == "channel") then
			state.creating = msg.create
		end
	elseif not ctx.connected and state.creating and msg.name and type(msg.value) == "string" then
		state.name = if #msg.value <= 256 then msg.value else ""
	elseif not ctx.connected and state.creating and msg.add then
		create(state)
	elseif msg.select and msg.epoch == state.epoch then
		local picked = find(ctx.data.rooms, msg.select)
		if not picked then return nil end
		navigate(state, picked.id, nil)
		state.find, state.creating, state.name = "", nil, ""
		if ctx.connected and allowed(ctx, "select") then
			return { kind = "select", conversation = picked.id }
		end
	elseif msg.epoch == state.epoch and ctx.room then
		local room = ctx.room
		if msg.back then
			navigate(state, room.id, nil)
			return nil
		end
		if room.unloaded or (state.root and not ctx.parent) then return nil end
		local row = if msg.message then find(room.messages, msg.message) else nil
		if row and state.root and row.id ~= state.root and row.reply_to ~= state.root then return nil end
		if msg.thread and row then
			navigate(state, room.id, row.reply_to or row.id)
		elseif msg.page == 1 or msg.page == -1 then
			state.page = math.clamp(state.page + msg.page, 0, #room.messages)
			state.picking = nil
		elseif msg.read and allowed(ctx, "read") then
			if ctx.connected then
				if room.unread > 0 then return { kind = "read", conversation = room.id } end
				return nil
			end
			room.unread = if room.unread == 0 then 1 else 0
			state.revision += 1
		elseif msg.pick and row and allowed(ctx, "react") then
			state.picking = if state.picking == row.id then nil else row.id
		elseif row and table.find(EMOJI, msg.emoji) and allowed(ctx, "react") then
			state.picking = nil
			if ctx.connected then
				return { kind = "react", conversation = room.id, message = row.id, emoji = msg.emoji }
			end
			local old = row.reactions[msg.emoji] or 0
			row.reactions[msg.emoji] = if old == -1 then nil else -old - 1
			state.revision += 1
		elseif msg.draft and type(msg.value) == "string" and allowed(ctx, "send") then
			state.notice = nil
			if #msg.value > BODY then
				state.tooLong = true
				return nil
			end
			state.tooLong = nil
			setDraft(state, msg.value)
		elseif msg.post == state.draftRevision and not state.tooLong and allowed(ctx, "send") then
			local text = draft(state)
			if not label(text, BODY) then return nil end
			if ctx.connected then
				setDraft(state, "")
				state.notice = "Send requested · check the provider for delivery"
				return { kind = "send", conversation = room.id, reply_to = state.root, text = text }
			end
			if state.total >= MESSAGES then
				state.notice = `Local history is full ({MESSAGES} messages). Your draft is saved.`
				return nil
			end
			table.insert(room.messages, {
				id = freshId(state, room.messages), mine = true, author = "You",
				text = text, reply_to = state.root, reactions = {},
			})
			state.total += 1
			state.revision += 1
			state.page, state.find = 0, ""
			setDraft(state, "")
		end
	end
	return nil
end

return component {
	example = { preview = true },
	build = function(props: any): any
		if props.preview then return ui.text "Messaging data" end
		return {
			session = session, snapshot = snapshot, change = change, find = find, refresh = refresh,
			draft = draft, allowed = allowed, emoji = EMOJI, presence = PRESENCE, delivery = DELIVERY,
		}
	end,
}
