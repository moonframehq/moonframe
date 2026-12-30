-- One guarded instance per parent and id. Controlled mode only emits
-- requests. Local receivers resolve references against the current items.
local model: any = use "desktop-shelf-model" {}
local views = use "desktop-shelf-views"

type Props = { id: string, title: string?, items: { any }?, backend: any? }

-- Keep private filenames, picker replies and all controlled data out of
-- serialized state. Session ids beginning with + cannot collide with props.
local session: any
local loaded: any
local data: any
local problem: string?
local version = math.random(1, 0x7fffffff)

local function reset(state: any)
	session = {
		tab = "shelf", files = {}, records = {}, serial = 0, preferred = {}, narrow = session and session.narrow,
		history = table.clone(state.history or {}), scroll = 0,
	}
end

local function init(previous: any, props: Props): any
	local state = previous or (if props.backend ~= nil then { controlled = true }
		else { records = {}, preferred = {}, history = {} })
	loaded = nil
	reset(state)
	return state
end

local function record(state: any, item: any): any
	if data.scope then return nil end
	local records = if item.private then session.records else state.records
	return records[item.id]
end

local function current(state: any, raw: any): any
	if not raw then return nil end
	local info = record(state, raw)
	if not info then return raw end
	if info.removed then return nil end
	if not info.revoked and info.pinned == nil then return raw end
	local item = table.clone(raw)
	if info.revoked then item.state = "revoked" end
	if info.pinned ~= nil then item.pinned = info.pinned end
	return item
end

local function onShelf(state: any, id: string): any
	if data.index[id] then return current(state, data.index[id]) end
	for _, file in session.files do
		if file.id == id then return current(state, file) end
	end
	return nil
end

local function refresh(state: any, props: Props): boolean
	if loaded == props then return data ~= nil end
	loaded = props
	version += 1
	local scope = data and data.scope
	data, problem = model.snapshot(props)
	if (props.backend ~= nil) ~= (state.controlled == true) then
		data, problem = nil, "Use another shelf id to change modes."
	end
	if not data or scope ~= data.scope then reset(state) end
	session.choose, session.confirm, session.notice = nil, nil, nil
	return data ~= nil
end

local function move(tab: string, selected: string?)
	session.tab, session.selected = tab, selected
	session.choose, session.confirm, session.notice = nil, nil, nil
	session.scroll += 1
end

local function addFiles(paths: any)
	if type(paths) ~= "table" then return end
	local added = 0
	for _, path in paths do
		if #session.files >= 64 then break end
		local file = model.file(path, session.serial + 1)
		if file then
			table.insert(session.files, file)
			added += 1
			session.serial += 1
			if added == 1 then move("shelf", file.id) end
		end
	end
	if added == 0 then
		session.notice = "Choose a local file. Up to 64 names fit in this session."
	else
		session.notice = `Added {added} · names only, for this session`
	end
end

local function remember(state: any, item: any, description: string)
	local event = { item = item.id, revision = item.revision, description = description }
	local function append(history: any)
		table.insert(history, 1, event)
		if #history > 40 then table.remove(history) end
	end
	append(session.history)
	if not data.scope and not item.private then append(state.history) end
end

local function preferred(state: any, item: any): any
	return if item.private or data.scope then session.preferred else state.preferred
end

local function options(state: any, item: any): { any }
	local offers = model.actions(data, item)
	local choices = {}
	for _, offer in offers do
		local key = model.key(offer)
		local pref = preferred(state, item)[key]
		local choice: any = { key = key, offer = offer }
		for _, receiver in offer.receivers do
			if pref and pref.id == receiver.id and pref.generation == receiver.generation then choice.favorite = receiver end
		end
		table.insert(choices, choice)
	end
	return choices
end

local function request(state: any, props: Props, item: any, kind: string, choice: any, receiver: any): any
	local event: any = {
		workspace = props.id, scope = data.scope, kind = kind, item = item.id, revision = item.revision,
	}
	local description = ({ pin = if item.pinned then "Unpin" else "Pin", remove = "Remove", revoke = "Revoke" })[kind]
	if kind == "invoke" then
		event.action, event.representation = choice.offer.action, choice.offer.representation
		event.receiver, event.generation = receiver.id, receiver.generation
		description = `{model.verbs[event.action]} → {receiver.title}`
	elseif kind == "pin" then
		event.pinned = not item.pinned
	end
	session.notice = `Requested · {description}`
	remember(state, item, session.notice)
	return { { to = "parent", msg = { shelf = event } } }
end

local function save(state: any, item: any, info: any)
	local records = if item.private then session.records else state.records
	records[item.id] = info
end

local function manage(state: any, props: Props, item: any, kind: string): any
	if not data.allowed[kind] or (kind == "revoke" and item.state ~= "active") then return nil end
	session.choose = nil
	if kind ~= "pin" and session.confirm ~= kind then
		session.confirm = kind
		return nil
	end
	session.confirm = nil
	if data.scope then return request(state, props, item, kind, nil, nil) end
	if kind == "pin" then
		local info = record(state, item) or {}
		info.pinned = not item.pinned
		save(state, item, info)
		remember(state, item, if info.pinned then "Pinned" else "Unpinned")
	elseif kind == "revoke" then
		save(state, item, { revoked = true, pinned = item.pinned })
		remember(state, item, "Revoked")
	else
		if item.private then
			for i, file in session.files do
				if item.id ~= file.id then continue end
				table.remove(session.files, i)
				break
			end
			session.records[item.id] = nil
		else
			save(state, item, { removed = true })
		end
		move("shelf", nil)
		remember(state, item, "Removed")
	end
	return nil
end

local function choose(state: any, props: Props, item: any, msg: any): any
	if session.confirm then return nil end
	for _, choice in options(state, item) do
		if choice.key ~= msg.offer then continue end
		if msg.op == "choose" then
			session.choose = choice.key
			return nil
		end
		for _, receiver in choice.offer.receivers do
			if receiver.id ~= msg.receiver or receiver.generation ~= msg.generation then continue end
			if msg.op == "quick" then
				if receiver ~= choice.favorite or session.choose then return nil end
			elseif session.choose ~= choice.key then
				return nil
			elseif msg.op == "prefer" then
				preferred(state, item)[choice.key] = if receiver == choice.favorite then nil
					else { id = receiver.id, generation = receiver.generation }
				return nil
			elseif msg.op ~= "deliver" then
				return nil
			end
			session.choose = nil
			if data.scope then return request(state, props, item, "invoke", choice, receiver) end
			local info = record(state, item) or {}
			if info[receiver.id] ~= item.revision then
				info[receiver.id] = item.revision
				if receiver.id == "tasks" then info.done = nil end
				if receiver.id == "reading" then info.read = nil end
				save(state, item, info)
				remember(state, item, `{model.verbs[choice.offer.action]} → {receiver.title}`)
			end
			move(receiver.id, item.id)
			return nil
		end
	end
	return nil
end

local function received(item: any, info: any, tab: string): boolean
	return info ~= nil and item.state == "active" and info[tab] == item.revision
end

local function update(state: any, msg: any, props: Props)
	if type(msg) ~= "table" or not refresh(state, props) then return state end
	if msg.measured and type(msg.width) == "number" then
		local narrow = msg.width < 660
		if narrow == session.narrow then return nil end
		session.narrow = narrow
		return state
	end
	if session.canPick and not data.scope then
		if msg.picked and session.awaiting == msg.picked then
			session.awaiting = nil
			if not msg.cancelled then addFiles(msg.paths) end
			version += 1
			return state
		end
		if msg.dropped then
			addFiles(msg.paths)
			version += 1
			return state
		end
	end
	if msg.version ~= version then return state end
	version += 1
	session.notice = nil
	if msg.op == "pick" and session.canPick and not data.scope then
		session.awaiting = version
		return state, { { to = "app:pick", msg = {
			kind = "open", multiple = true, prompt = "Add names", reply = { picked = version },
		} } }
	end
	if msg.tab == "shelf" or msg.tab == "history" then
		move(msg.tab, nil)
		return state
	end
	if not data.scope then
		for _, destination in model.destinations do
			if msg.tab ~= destination.id then continue end
			move(msg.tab, nil)
			return state
		end
	end
	if msg.op == "cancel" then
		session.choose, session.confirm = nil, nil
		return state
	end
	if msg.op == "back" then
		session.selected, session.choose, session.confirm = nil, nil, nil
		session.browse = true
		return state
	end
	if not msg.item then return state end
	local item = onShelf(state, msg.item)
	if not item or item.revision ~= msg.revision then return state end
	local info = record(state, item)
	if msg.op == "select" then
		if session.tab ~= "shelf" and session.tab ~= "history" and not received(item, info, session.tab) then return state end
		session.selected, session.browse = item.id, nil
		session.choose, session.confirm = nil, nil
		if session.tab == "history" then move("shelf", item.id) end
		return state
	end
	if session.selected ~= item.id then return state end
	if session.tab == "shelf" then
		if msg.op == "pin" or msg.op == "revoke" or msg.op == "remove" then
			return state, manage(state, props, item, msg.op)
		end
		return state, choose(state, props, item, msg)
	end
	if data.scope or not received(item, info, session.tab) then return state end
	if msg.op == "source" then
		move("shelf", item.id)
	elseif msg.op == "dismiss" then
		info[session.tab] = nil
		remember(state, item, "Cleared from destination")
		move(session.tab, nil)
	elseif msg.op == "toggle" and session.tab == "reading" then
		info.read = not info.read
	elseif msg.op == "toggle" and session.tab == "tasks" then
		info.done = not info.done
	end
	return state
end

local function build(props: Props, state: any, app: any): Element
	if not refresh(state, props) then return ui.text { problem or "Invalid shelf", tone = "danger", wrap = true } end
	-- A received window has no host capabilities and cannot ask app:pick.
	session.canPick = not data.scope and app ~= nil and app.capabilities ~= nil
	local rows, rest = {}, {}
	local selected: any
	local tab = session.tab
	if tab == "history" then
		for _, event in session.history do
			local item = onShelf(state, event.item)
			table.insert(rows, { item = if item and item.revision == event.revision then item else nil, event = event })
		end
	else
		for _, source in { data.items, session.files } do
			for _, raw in source do
				local item = current(state, raw)
				if not item then continue end
				local info = if tab == "shelf" then nil else record(state, item)
				if tab ~= "shelf" and not received(item, info, tab) then continue end
				local row = { item = item, done = (tab == "tasks" and info.done) or (tab == "reading" and info.read) }
				table.insert(if item.pinned then rows else rest, row)
				if item.id == session.selected then selected = row end
			end
		end
		table.move(rest, 1, #rest, #rows + 1, rows)
		if not selected and not (session.narrow and session.browse) then selected = rows[1] end
		session.selected = selected and selected.item.id
	end
	return views {
		title = if model.label(props.title, 80) then props.title else "Desktop shelf",
		session = session, rows = rows, selected = selected, version = version, data = data, model = model,
		choices = if selected and tab == "shelf" then options(state, selected.item) else {},
	}
end

return component<<Props>> {
	title = "Desktop Shelf", category = "Simple", icon = "layers", guarded = "alone",
	description = "A typed shelf with pinned cards, explicit handoffs, preferred receivers and local reading, board and task views.",
	when = "Mount in a growing window. Supply display items for local use or a controlled backend from a trusted parent.",
	props = {
		id = "Stable shelf id. Keep local and controlled ids separate.",
		title = "Optional heading",
		items = "Local references with id, label, kind, optional text, origin, representations, revision, state and pinned.",
		backend = "Controlled snapshot with scope, items, online, actions, offers and status. See apps/simple/shelf.md.",
	},
	example = { id = "desk", items = {
		{ id = "walk", label = "Garden walk", kind = "note", text = "Bring a sketchbook." },
		{ id = "plan", label = "Site plan", kind = "document" },
	} },
	init = init, update = update, build = build,
}
