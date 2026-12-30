local diff = use "diff-view"
local segmented = use "segmented"

local samples: { [string]: any } = {
	Inventory = { before = "status: 200\nstock: 3\nwarehouse: East", after = "status: 200\nstock: 0\nwarehouse: West" },
	Checkout = { before = "status: 200\nmessage: OK", after = "status: 409\nmessage: Item sold out\nretry: false" },
}

return mod<<any>> {
	tab = { title = "Compare responses", icon = "braces", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { selected = "Inventory", changes = {}, split = true } end,
	update = function(state, msg)
		if msg.select then state.selected = msg.select
		elseif msg.edit then state.changes[msg.edit] = msg.value
		elseif msg.reset then state.changes[state.selected] = nil
		elseif msg.layout then state.split = msg.layout == "split" end
	end,
	view = function(state)
		local pair = samples[state.selected]
		local candidate = state.changes[state.selected] or pair.after
		local before, after = string.split(pair.before, "\n"), string.split(candidate, "\n")
		local lines: { any } = {}
		local changed = 0
		for i = 1, math.max(#before, #after) do
			if before[i] == after[i] then
				table.insert(lines, { kind = "ctx", old = i, new = i, text = before[i] })
				continue
			end
			changed += 1
			if before[i] then table.insert(lines, { kind = "del", old = i, text = before[i] }) end
			if after[i] then table.insert(lines, { kind = "add", new = i, text = after[i] }) end
		end
		return ui.column { grow = true, padding = "normal", gap = "normal",
			ui.text { "API responses · Demo snapshots", size = "title", weight = "semibold" },
			segmented { selected = state.selected, options = { { label = "Inventory" }, { label = "Checkout" } } },
			ui.row { align = "center", ui.text { "Edit candidate", weight = "medium" }, ui.spacer(),
				ui.button { "Reset", small = true, msg = { reset = true } } },
			ui.input { id = state.selected, multiline = true, value = candidate, change = { edit = state.selected } },
			ui.text { `{changed} differing lines against baseline`, tone = "muted" },
			diff { grow = true, split = state.split, switch = "layout", hunks = { { header = "Baseline / Candidate", lines = lines } } },
		}
	end,
}
