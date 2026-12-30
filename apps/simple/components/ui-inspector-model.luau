-- The same closed set of declarations drives validation, controls and diffs.
-- No node supplies element props, handlers or executable source.
type Field = { key: string, label: string, choices: { any }, default: any }
local common: { Field } = {
	{ key = "visible", label = "Visibility", choices = { true, false } },
	{ key = "minimum", label = "Minimum width", choices = { 0, 240, 320, 400 } },
}
local fields: { [string]: { Field } } = {
	stack = {
		{ key = "flow", label = "Direction", choices = { "column", "row" } },
		{ key = "gap", label = "Gap", choices = { 0, 4, 8, 12, 16 }, default = 8 },
		{ key = "padding", label = "Padding", choices = { 0, 4, 8, 12, 16 } },
		{ key = "fill", label = "Fill", choices = { "plain", "muted", "tint" } },
	},
	text = {
		{ key = "size", label = "Size", choices = { "small", "normal", "large", "title" }, default = "normal" },
		{ key = "weight", label = "Weight", choices = { "normal", "medium", "bold" } },
		{ key = "tone", label = "Tone", choices = { "normal", "muted", "accent" } },
	},
	button = {
		{ key = "variant", label = "Style", choices = { "primary", "outline", "ghost" } },
	},
	input = {},
	toggle = {},
}
for _, list in fields do
	for i, field in common do
		table.insert(list, i, field)
	end
end

local widths = { 220, 280, 360, 440 }

local function array(t: any): boolean
	if type(t) ~= "table" then return false end
	local n = 0
	for k in t do
		if type(k) ~= "number" or k % 1 ~= 0 or k < 1 or k > #t then return false end
		n += 1
	end
	return n == #t
end

local function schema(root: any): any
	local nodes, order, signature = {}, {}, {}
	local function visit(spec: any, parent: any, depth: number): string?
		if depth >= 8 or #order >= 64 then return "Use up to 64 nodes and 8 levels." end
		if type(spec) ~= "table" or type(spec.id) ~= "string" or #spec.id > 32
			or not string.match(spec.id, "^[a-z0-9_%-]+$") or nodes[spec.id] then
			return "Give each node a unique short lowercase id."
		end
		local id, kind = spec.id, spec.kind
		local list = fields[kind]
		if not list then return "Choose stack, text, input, toggle or button." end
		local name = if spec.name == nil then id else spec.name
		if type(name) ~= "string" or #name > 64 or not string.find(name, "%S") then
			return "Use a short, nonempty layer name."
		end
		if kind ~= "stack" and (type(spec.label) ~= "string" or #spec.label > 512) then
			return "Supply a plain text label of up to 512 bytes on every leaf."
		end
		local node: any = {
			id = id, name = name, kind = kind, label = spec.label, depth = depth,
			parent = parent, children = {}, fields = list, base = {}, current = {},
		}
		if parent then table.insert(parent.children, node) end
		nodes[id] = node
		table.insert(order, node)
		-- Content changes (including a draft or a new button label) do not
		-- invalidate history. Structural or baseline layout changes do.
		table.insert(signature, `{depth}/{id}/{kind}`)
		for _, field in list do
			local value = spec[field.key]
			if value == nil then value = field.default or field.choices[1] end
			if not table.find(field.choices, value) then return `Unsupported {field.key} on {id}.` end
			node.base[field.key] = value
			table.insert(signature, tostring(value))
		end
		if kind ~= "stack" then
			return if spec.children ~= nil then "Only stacks can have children." else nil
		end
		if not array(spec.children) then return "Give each stack an ordered list of children." end
		for _, child in spec.children do
			local problem = visit(child, node, depth + 1)
			if problem then return problem end
		end
		return nil
	end
	local problem = visit(root, nil, 0)
	if problem then return { problem = problem } end
	return { nodes = nodes, order = order, signature = table.concat(signature, "|") }
end

local function read(props: any, state: any): any
	local m = schema(props.root)
	if m.problem then return m end
	local layout = state.layout
	if not layout or layout.signature ~= m.signature then
		layout = { signature = m.signature, edits = {}, past = {}, future = {} }
	end
	m.layout = layout
	m.selected = m.nodes[state.selected] or m.nodes[props.selected] or m.order[1]
	m.width = state.width or (if table.find(widths, props.width) then props.width else 280)
	m.changes = {}
	for _, node in m.order do
		local edits = layout.edits[node.id] or {}
		for _, field in node.fields do
			local key = field.key
			local value = edits[key]
			if value == nil then value = node.base[key] end
			node.current[key] = value
			if value ~= node.base[key] then
				table.insert(m.changes, { id = node.id, key = key, label = field.label, before = node.base[key], after = value })
			end
		end
		node.draw = if state.before then node.base else node.current
		node.blocker = node.parent and node.parent.blocker
		if node.blocker then continue end
		if not node.draw.visible or m.width < node.draw.minimum then node.blocker = node end
	end
	return m
end

-- Store property deltas alone. The parent owns input, toggle and button state.
local function apply(layout: any, delta: any, value: any)
	local edits = layout.edits[delta.id] or {}
	edits[delta.key] = value
	layout.edits[delta.id] = edits
end

local function update(state: any, msg: any, props: any)
	if type(msg) ~= "table" then return state end
	if msg.measured and type(msg.width) == "number" then
		state.compact = msg.width < 850
		state.narrow = msg.width < 610
		return state
	elseif table.find(widths, msg.width) then
		state.width = msg.width
		return state
	elseif type(msg.before) == "boolean" then
		state.before = msg.before
		return state
	elseif type(msg.interact) == "boolean" then
		state.interact = msg.interact and props.events == true
		return state
	end
	local m = read(props, state)
	if m.problem then return state end
	local layout = m.layout
	state.layout = layout
	if m.nodes[msg.pick] then
		state.selected = msg.pick
	elseif msg.action and state.interact and props.events == true then
		local node = m.nodes[msg.action]
		if not node or node.blocker then return state end
		local event: any = { inspector = props.id, action = node.id, kind = node.kind }
		if node.kind == "input" and type(msg.value) == "string" then
			event.value = msg.value
		elseif node.kind == "toggle" then
			event.value = not (type(props.values) == "table" and props.values[node.id] == true)
		elseif node.kind ~= "button" then
			return state
		end
		return state, { { to = "parent", msg = event } }
	elseif msg.history == "undo" or msg.history == "redo" then
		local undo = msg.history == "undo"
		local from = if undo then layout.past else layout.future
		local delta: any = table.remove(from)
		if not delta then return state end
		apply(layout, delta, if undo then delta.old else delta.new)
		table.insert(if undo then layout.future else layout.past, delta)
		state.before = false
	elseif msg.edit and m.nodes[msg.edit] then
		local node = m.nodes[msg.edit]
		local key = msg.key
		local old = node.current[key]
		if old == nil then return state end
		local value = if msg.revert then node.base[key] else msg.value
		if old == value then return state end
		for _, field in node.fields do
			if field.key ~= key or not table.find(field.choices, value) then continue end
			local delta = { id = node.id, key = key, old = old, new = value }
			apply(layout, delta, value)
			table.insert(layout.past, delta)
			if #layout.past > 64 then table.remove(layout.past, 1) end
			layout.future, state.before = {}, false
			break
		end
	end
	return state
end

local model = { read = read, update = update, widths = widths }
return component {
	title = "Inspector Model",
	category = "Simple",
	icon = "layers",
	description = "Public declarations, visibility rules and reversible edits for ui-inspector.",
	when = "Internal to ui-inspector.",
	props = {},
	example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Inspector model" else model
	end,
}
