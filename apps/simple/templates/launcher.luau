-- A local palette. Bind the actions below to the window's own state.
-- The separate Launcher activity owns access to installed applications.
local search = use "search-field"
local actions = { "Compact rows", "Show shortcuts", "Pin calculator", "Show recent actions" }

-- Parse two numbers explicitly. Never evaluate the input as code.
local function calculate(text: string): string?
	local left, op, right = string.match(text, "^%s*(%-?[%d%.]+)%s*([+*/%-])%s*(%-?[%d%.]+)%s*$")
	local a, b = tonumber(left), tonumber(right)
	if not a or not b then return nil end
	if op == "/" and b == 0 then return "Cannot divide by zero" end
	local result = if op == "+" then a + b elseif op == "-" then a - b elseif op == "*" then a * b else a / b
	return if math.abs(result) < math.huge then tostring(result) else "Number out of range"
end

local function score(name: string, query: string): number
	if query == "" then return 1 end
	local text = string.lower(name)
	local start = string.find(text, query, 1, true)
	if start then return if start == 1 then 4 else 3 end
	local cursor = 0
	for ch in string.gmatch(query, "%S") do
		local found = string.find(text, ch, cursor + 1, true)
		if not found then return 0 end
		cursor = found
	end
	return 2
end

type Match = { name: string, order: number }
local function matches(state: any): { string }
	local ranked: { Match } = {}
	local result = {}
	for i, name in actions do
		local weight = score(name, string.lower(state.query))
		if weight == 0 then continue end
		local rank = table.find(state.recent, name) or (#actions + i)
		table.insert(ranked, { name = name, order = (2 * #actions + 1) * weight - rank })
	end
	table.sort(ranked, function(a: Match, b: Match) return a.order > b.order end)
	for _, item in ranked do table.insert(result, item.name) end
	return result
end

return mod<<any>> {
	tab = { title = "Quick actions", icon = "search", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		local state = previous or { query = "", enabled = {} }
		state.recent = state.recent or {}
		state.highlight = 1
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then return end
		if msg.msg == "query" or msg.clear then
			state.query, state.highlight = if msg.clear then "" else msg.value, 1
			return
		end
		local items = matches(state)
		if #items == 0 then return end
		if msg.step then
			state.highlight = (state.highlight - 1 + msg.step) % #items + 1
			return
		end
		local name = if msg.submit then items[state.highlight] else msg.toggle
		if not name or not table.find(items, name) then return end
		state.enabled[name] = not state.enabled[name]
		local at = table.find(state.recent, name)
		if at then table.remove(state.recent, at) end
		table.insert(state.recent, 1, name)
		state.query, state.highlight = "", 1
	end,
	view = function(state)
		local rows: { any } = {}
		for i, name in matches(state) do
			table.insert(rows, ui.button {
				name, icon = if state.enabled[name] then "circle-check" else "circle",
				variant = if i == state.highlight then "primary" else "ghost",
				small = state.enabled["Compact rows"], msg = { toggle = name },
			})
		end
		local answer = calculate(state.query)
		return ui.column { grow = true, scroll = true, padding = "large", gap = "normal",
			ui.text { "Quick actions · This window only", weight = "semibold", size = "title" },
			search {
				id = "commands", icon = true, focus = true, value = state.query, change = "query",
				cancel = { clear = true }, submit = { submit = true }, previous = { step = -1 }, next = { step = 1 },
				placeholder = "Filter actions or try 42 * 8",
			},
			state.enabled["Show shortcuts"] and ui.text { "Esc clears the search · ↑ ↓ select · Enter toggles", tone = "muted" },
			state.enabled["Show recent actions"] and ui.text { "Recent · " .. table.concat(state.recent, ", "), wrap = true, tone = "muted" },
			(answer or state.enabled["Pin calculator"]) and ui.text { answer or "Calculator · +   −   *   /", size = "title" },
			not answer and #rows == 0 and ui.text { "No matching commands", tone = "muted" },
			table.unpack(rows),
		}
	end,
}
