-- Moonframe's `ui`, `use`, `component` and `mod` for the page: enough of the
-- app's own (crates/moonframe-core/src/prelude.luau) to run its components
-- and Simple's windows as they are. It runs in Sheprd's web Luau VM, whose
-- own elements are not Moonframe's, so a drawn tree leaves as JSON in the
-- data of a `send`.

local ui: any = {}
local function element(kind: string, primary: string?)
	ui[kind] = function(props: any)
		if type(props) == "string" and primary then
			props = { [primary] = props }
		end
		props = props or {}
		if primary and props[1] ~= nil and props[primary] == nil then
			props[primary] = props[1]
			props[1] = nil
		end
		props.type = kind
		return props
	end
end
for _, kind in { "row", "column", "divider", "spacer", "input", "line", "map", "overlay", "progress" } do
	element(kind)
end
element("text", "text")
element("icon", "name")
element("button", "label")
element("image", "src")

local FILES: { [string]: () -> any } = {}
local WINDOWS: { [string]: () -> any } = {}
local STYLES: { [string]: any } = {}
local loaded: { [string]: any } = {}

local function component(definition: any)
	return definition
end

local function mod(definition: any)
	return definition
end

-- A component that keeps a state gets its own messages, as in the app: they
-- go out marked with whose they are. `parts` is every such state, by id.
local parts: { [string]: any } = {}
local live: { [string]: any } = {}
local SENDS = { "msg", "change", "pointer", "toggle", "accept", "locate", "routed", "dismiss" }

local function claim(node: any, part: string)
	if type(node) ~= "table" then
		return
	end
	if node.to == "parent" then
		node.to = nil
	else
		for _, key in SENDS do
			local msg = node[key]
			if msg ~= nil and msg ~= false and not (type(msg) == "table" and msg.part) then
				node[key] = { part = part, msg = msg }
			end
		end
	end
	for _, pin in node.pins or {} do
		claim(pin, part)
	end
	claim(node.content, part)
	for index, child in node do
		if type(index) == "number" then
			claim(child, part)
		end
	end
end

local function stateful(name: string, definition: any, props: any): any
	local part = `{name}:{props.id or ""}`
	if not live[part] then
		-- What it sends as it starts goes to providers, which the page hasn't.
		parts[part] = if definition.init then (definition.init(parts[part], props)) else parts[part]
	end
	live[part] = { update = definition.update, props = props }
	local tree = definition.build(props, parts[part], APP)
	claim(tree, part)
	return tree
end

local function use(name: string)
	if not loaded[name] then
		local definition = (FILES[name] or error(`no component {name}`))()
		for rule, look in definition.styles or {} do
			STYLES[rule] = look
		end
		loaded[name] = function(props: any)
			if definition.update then
				return stateful(name, definition, props or {})
			end
			return definition.build(props or {}, nil, APP)
		end
	end
	return loaded[name]
end

local ESCAPES = { ['"'] = '\\"', ["\\"] = "\\\\", ["\n"] = "\\n", ["\r"] = "\\r", ["\t"] = "\\t" }

-- `value` as JSON, in pieces the VM lets out: at most 4096 bytes each.
local function json(value: any): { string }
	local pieces: { string }, now: { string }, size = {}, {}, 0
	local function put(text: string)
		if size + #text > 4000 then
			table.insert(pieces, table.concat(now))
			now, size = {}, 0
		end
		table.insert(now, text)
		size += #text
	end
	local write
	local function entries(item: any)
		-- A child left out (`cond and ui.text`) is a hole or a boolean.
		local last = 0
		for key in item do
			if type(key) == "number" then
				last = math.max(last, key)
			end
		end
		local first = true
		put("[")
		for index = 1, last do
			local child = item[index]
			if child ~= nil and type(child) ~= "boolean" then
				if not first then
					put(",")
				end
				first = false
				write(child)
			end
		end
		put("]")
	end
	function write(item: any)
		local kind = type(item)
		if kind == "string" then
			put('"' .. string.gsub(item, '[%c"\\]', ESCAPES) .. '"')
		elseif kind == "table" and item.type == nil and #item > 0 then
			entries(item)
		elseif kind == "table" then
			put("{")
			local first = true
			for key, field in item do
				if type(key) == "string" then
					if not first then
						put(",")
					end
					first = false
					write(key)
					put(":")
					write(field)
				end
			end
			if item.type ~= nil then
				put(if first then '"c":' else ',"c":')
				entries(item)
			end
			put("}")
		else
			put(tostring(item))
		end
	end
	write(value)
	table.insert(pieces, table.concat(now))
	return pieces
end
