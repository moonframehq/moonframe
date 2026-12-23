local checkbox = use "checkbox"
local progress = use "progress"

local TITLE = "My list"
local ITEMS = {
}

return mod {
	tab = { title = "List", icon = "list-checks", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.done = state.done or {}
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.tick then
			state.done[msg.tick] = not state.done[msg.tick] or nil
		end
	end,
	view = function(state, app)
		local rows, done = {}, 0
		for _, item in ITEMS do
			local ticked = state.done[item] == true
			done += if ticked then 1 else 0
			table.insert(rows, ui.row { align = "center", style = { gap = 14, padding = { 13, 0 }, border = "bottom", border_color = "border" },
				checkbox { checked = ticked, msg = { tick = item } },
				ui.text { item, size = "large", tone = if ticked then "muted" else nil },
			})
		end
		return ui.column { grow = true, scroll = true, style = { padding = 40, gap = 22 },
			ui.row { align = "end",
				ui.text { TITLE, size = "headline", weight = "semibold" },
				ui.spacer(),
				ui.text { if #ITEMS == 0 then "" elseif done == #ITEMS then "All done" else `{done} of {#ITEMS}`, tone = "muted" },
			},
			#ITEMS > 0 and progress { value = done / #ITEMS, width = 400 },
			ui.column { style = { gap = 0 }, table.unpack(rows) },
			#ITEMS == 0 and ui.text { "Nothing here yet. Tell the chat what goes on it.", tone = "muted" },
		}
	end,
}
