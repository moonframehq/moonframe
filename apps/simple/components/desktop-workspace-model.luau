-- Pure layout projection and a reducer for the owning window. Only layout
-- preferences belong in state. Builders, shared values and routes stay out.
local function valid(id: any): boolean
	return type(id) == "string" and #id <= 32 and string.match(id, "^[a-z0-9_-]+$") ~= nil
end

local function project(p: any): any
	local s = p.state
	local byId, open = {}, {}
	if not valid(p.id) or #p.panes < 1 or #p.panes > 6 then
		return { error = "Give this desktop an id and one to six panes." }
	end
	for _, pane in p.panes do
		if not valid(pane.id) or byId[pane.id] then
			return { error = "Use distinct pane ids of 1–32 lowercase letters, digits, - or _." }
		end
		byId[pane.id] = pane
		if s.hidden and s.hidden[pane.id] then continue end
		table.insert(open, pane.id)
	end
	-- An old selection or a removal can leave only hidden panes.
	if #open == 0 then table.insert(open, p.panes[1].id) end
	local focus = if table.find(open, s.focus) then s.focus else open[1]
	local split = s.mode == "split"
	local shown = open
	if split and #open > 1 then
		local other = if focus ~= open[1] then focus
			elseif s.partner ~= open[1] and table.find(open, s.partner) then s.partner else open[2]
		shown = { open[1], other }
	end
	local compact = s.narrow or (#shown > 2 and s.short) or (#shown > 4 and s.medium)
	if compact or s.maximized then shown = { focus } end
	-- Tile in columns, at most two rows deep. Leave the first pane full
	-- height when there's an odd one out, e.g. one proof and two editors.
	local columns, index = {}, 1
	local count = if #shown <= 2 then #shown else math.ceil(#shown / 2)
	local singles = 2 * count - #shown
	for col = 1, count do
		local column = { shown[index] }
		index += 1
		if col > singles then
			table.insert(column, shown[index])
			index += 1
		end
		table.insert(columns, column)
	end
	return {
		byId = byId, open = open, focus = focus, split = split, compact = compact,
		shown = shown, columns = columns, signature = (if split then "split:" else "tile:") .. table.concat(shown, ":"),
	}
end

local function selectPane(s: any, id: string, d: any)
	if s.hidden then s.hidden[id] = nil end
	s.focus = id
	if id ~= d.open[1] then s.partner = id end
end

-- Child controls can claim focus on edit without reopening a hidden child.
local function focus(p: any, id: string): boolean
	local d = project(p)
	if d.error or not table.find(d.shown, id) then return false end
	selectPane(p.state, id, d)
	return true
end

-- Buttons carry a name and version, never the object or a destination.
-- Look up the current routing table again at delivery.
local function offer(p: any, d: any, source: string, name: string): any
	local route = p.actions and p.actions[name]
	if not route or route.from ~= source or not d.byId[route.target] then return nil end
	local object = p.objects and p.objects[route.object]
	if not object or object.value == nil or type(object.revision) ~= "number" then return nil end
	return {
		desktop = p.id, op = "action", pane = source, name = name,
		revision = object.revision, sequence = p.state.sequence or 0,
	}
end

local function deliver(p: any, d: any, msg: any): any
	if type(msg.name) ~= "string" or not table.find(d.shown, msg.pane) then return nil end
	local current = offer(p, d, msg.pane, msg.name)
	if not current or current.revision ~= msg.revision or current.sequence ~= msg.sequence then return nil end
	local route = p.actions[msg.name]
	p.state.sequence = current.sequence + 1
	selectPane(p.state, route.target, d)
	return { name = msg.name, target = route.target, value = p.objects[route.object].value }
end

local function resize(s: any, d: any, msg: any)
	if msg.signature ~= d.signature or type(msg.sizes) ~= "table" then return end
	local slot = msg.slot
	local group = if slot == 0 then d.columns else d.columns[slot]
	if not group or #group < 2 or #msg.sizes ~= #group then return end
	local sizes = {}
	for i = 1, #group do
		local n = msg.sizes[i]
		if type(n) ~= "number" or not (n > 0 and n <= 100000) then return end
		sizes[i] = n
	end
	local key = if d.split then "split" else "tile"
	s[key] = s[key] or {}
	s[key][tostring(slot)] = { signature = d.signature, sizes = sizes }
end

local function update(p: any, msg: any): any
	if type(msg) ~= "table" or msg.desktop ~= p.id then return nil end
	local s, op, id = p.state, msg.op, msg.pane
	if op == "measure" then
		if type(msg.width) == "number" and msg.width > 0 then
			s.narrow, s.medium = msg.width < 540, msg.width < 810
		end
		if type(msg.height) == "number" and msg.height > 0 then s.short = msg.height < 390 end
		return nil
	end
	local d = project(p)
	if d.error then return nil end
	if op == "action" then return deliver(p, d, msg) end
	if op == "resize" then
		resize(s, d, msg)
	elseif op == "tile" or op == "split" then
		if table.find(d.shown, id) then selectPane(s, id, d) end
		s.mode, s.maximized = op, nil
	elseif op == "next" or op == "previous" then
		local i = table.find(d.open, id) or table.find(d.open, d.focus) or 1
		selectPane(s, d.open[(i - 1 + (if op == "next" then 1 else -1)) % #d.open + 1], d)
	elseif op == "show" and d.byId[id] then
		selectPane(s, id, d)
	elseif op == "zoom" and table.find(d.shown, id) then
		selectPane(s, id, d)
		s.maximized = not s.maximized
	elseif op == "hide" and #d.open > 1 and table.find(d.shown, id) then
		s.hidden = s.hidden or {}
		s.hidden[id] = true
		if d.focus == id then
			local at = table.find(d.shown, id) or 1
			selectPane(s, d.shown[at + 1] or d.shown[at - 1] or project(p).focus, d)
		end
	end
	return nil
end

return component {
	example = { preview = true },
	build = function(props: any): any
		if props.preview then return ui.text "Desktop layout" end
		return { project = project, focus = focus, update = update, offer = offer }
	end,
}
