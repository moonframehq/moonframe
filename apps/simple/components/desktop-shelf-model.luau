-- Only project display data and typed ids. Nothing here interprets a link,
-- file path, markup, command, or provider address as an action.
local formats = {
	audio = "audio/wav", document = "application/pdf", image = "image/png",
	link = "text/uri-list", note = "text/plain", text = "text/plain", video = "video/mp4",
}
local states = { active = "Active", revoked = "Revoked", offline = "Offline", expired = "Expired" }
local verbs = { collect = "Collect", task = "Make task", play = "Play", preview = "Preview", edit = "Edit" }
local destinations = {
	{ id = "board", title = "Board", icon = "layout-grid" },
	{ id = "reading", title = "Reading list", icon = "book-open" },
	{ id = "tasks", title = "Tasks", icon = "list-checks" },
}

local function identifier(value: any): boolean
	return type(value) == "string" and #value <= 128 and string.match(value, "^[%w_][%w_%.%-:]*$") ~= nil
end

local function label(value: any, limit: number): boolean
	return type(value) == "string" and #value <= limit and not string.find(value, "%c") and string.find(value, "%S") ~= nil
end

local function mime(value: any): boolean
	return type(value) == "string" and #value <= 96 and string.match(value, "^[%w%.%+%-]+/[%w%.%+%-]+$") ~= nil
end

local function list(value: any, limit: number): boolean
	if type(value) ~= "table" or #value > limit then return false end
	local count = 0
	for i in value do
		if type(i) ~= "number" or i < 1 or i > #value or i % 1 ~= 0 then return false end
		count += 1
	end
	return count == #value
end

local function itemOf(row: any, controlled: boolean): any
	if type(row) ~= "table" or not identifier(row.id) or not identifier(row.kind) or not label(row.label, 160) then return nil end
	if controlled and (not identifier(row.revision) or not states[row.state] or row.representations == nil) then return nil end
	if row.revision ~= nil and not identifier(row.revision) or row.state ~= nil and not states[row.state] then return nil end
	local reps = row.representations
	if reps == nil then reps = { formats[row.kind] or "application/octet-stream" } end
	if not list(reps, 8) or #reps == 0 then return nil end
	for _, value in reps do
		if not mime(value) then return nil end
	end
	return {
		id = row.id, label = row.label, kind = row.kind, state = row.state or "active", pinned = row.pinned == true,
		revision = row.revision or "1", representations = reps, origin = if label(row.origin, 96) then row.origin else nil,
		text = if type(row.text) == "string" and #row.text <= 4096 then row.text else nil,
	}
end

local function offerOf(row: any): any
	if type(row) ~= "table" or not verbs[row.action] or not identifier(row.kind)
		or not mime(row.representation) or not list(row.receivers, 12) then return nil end
	local seen, receivers = {}, {}
	for _, receiver in row.receivers do
		if type(receiver) ~= "table" or not identifier(receiver.id) or seen[receiver.id]
			or not identifier(receiver.generation) or not label(receiver.title, 96) then return nil end
		seen[receiver.id] = true
		if receiver.enabled == true then
			table.insert(receivers, { id = receiver.id, title = receiver.title, generation = receiver.generation })
		end
	end
	return { action = row.action, kind = row.kind, representation = row.representation, receivers = receivers }
end

local function key(offer: any): string
	return `{offer.action}:{offer.kind}:{offer.representation}`
end

local function snapshot(props: any): (any, string?)
	local host = props.backend
	if not identifier(props.id) then return nil, "Give the shelf a short, stable id." end
	if host ~= nil and (type(host) ~= "table" or not identifier(host.scope) or props.items ~= nil) then
		return nil, "Supply a scope and items inside backend only."
	end
	local rows = if host then host.items elseif props.items == nil then {} else props.items
	if not list(rows, 256) then return nil, "Supply a list of up to 256 items." end
	local data: any = { items = {}, index = {}, offers = {}, allowed = {}, online = true }
	for _, row in rows do
		local item = itemOf(row, host ~= nil)
		if not item or data.index[item.id] then return nil, "Check item ids, labels, types, states and revisions." end
		data.index[item.id] = item
		table.insert(data.items, item)
	end
	if not host then
		data.allowed = { pin = true, revoke = true, remove = true, invoke = true }
		return data, nil
	end
	data.scope, data.online = host.scope, host.online == true
	if label(host.status, 240) then data.status = host.status end
	if data.online and type(host.actions) == "table" then
		for _, name in { "pin", "revoke", "remove", "invoke" } do
			data.allowed[name] = host.actions[name] == true
		end
	end
	if host.offers == nil then return data, nil end
	if not list(host.offers, 32) then return nil, "Supply a list of up to 32 offers." end
	local seen = {}
	for _, row in host.offers do
		local offer = offerOf(row)
		if not offer or seen[key(offer)] then return nil, "Check offers, receivers and generations." end
		seen[key(offer)] = true
		table.insert(data.offers, offer)
	end
	return data, nil
end

local function actions(data: any, item: any): { any }
	if item.state ~= "active" or not data.allowed.invoke then return {} end
	if not data.scope then
		local collect = { destinations[1] }
		if item.kind == "text" or item.kind == "note" or item.kind == "document" or item.kind == "link" then
			table.insert(collect, destinations[2])
		end
		local rep = item.representations[1]
		return {
			{ action = "collect", kind = item.kind, representation = rep, receivers = collect },
			{ action = "task", kind = item.kind, representation = rep, receivers = { destinations[3] } },
		}
	end
	local matches = {}
	for _, offer in data.offers do
		if offer.kind == item.kind and table.find(item.representations, offer.representation) and #offer.receivers > 0 then
			table.insert(matches, offer)
		end
	end
	return matches
end

-- A drop is a session-only reference to a name. A suffix is a display
-- hint, never evidence of content type or authority to open the file.
local extensions = {
	txt = { "text", "text/plain" }, md = { "text", "text/markdown" }, pdf = { "document", "application/pdf" },
	jpg = { "image", "image/jpeg" }, jpeg = { "image", "image/jpeg" }, png = { "image", "image/png" },
	wav = { "audio", "audio/wav" }, mp3 = { "audio", "audio/mpeg" }, mp4 = { "video", "video/mp4" },
}
local function file(path: any, number: number): any
	if type(path) ~= "string" or #path > 4096 or string.find(path, "%c") then return nil end
	local normal = string.gsub(path, "\\", "/")
	if not string.match(normal, "^/[^/]") and not string.match(normal, "^%a:/") then return nil end
	if string.find(normal, "/%.%./") or string.find(normal, "/%./") then return nil end
	local name = string.match(normal, "([^/]+)$")
	if not name or not label(name, 160) or name == "." or name == ".." then return nil end
	local ext = extensions[string.lower(string.match(name, "%.(%w+)$") or "")]
	return {
		id = `+{number}`, kind = if ext then ext[1] else "file", label = name, state = "active", revision = "1",
		representations = { if ext then ext[2] else "application/octet-stream" }, private = true, origin = "Name only",
	}
end

return component {
	example = { preview = true },
	build = function(props: any): any
		if props.preview then return ui.text "Shelf data" end
		return {
			snapshot = snapshot, actions = actions, key = key, file = file, destinations = destinations,
			verbs = verbs, states = states, label = label,
		}
	end,
}
