local slider = use "slider"
local task_check = use "task-check"

-- For one person.
local NEEDS = {
	{ "Flour", 60, "g" }, { "Buttermilk", 75, "ml" }, { "Eggs", 0.5, "" }, { "Butter", 10, "g" },
	{ "Sugar", 6, "g" }, { "Baking powder", 0.5, "tsp" }, { "Blueberries", 35, "g" },
}
local STEPS = {
	{ "Mix the dry things", "Flour, sugar, baking powder and a pinch of salt." },
	{ "Whisk the wet things", "Buttermilk, eggs and the melted butter." },
	{ "Fold them together", "Stop while there are still lumps." },
	{ "Rest the batter", "10 minutes. Warm the pan meanwhile." },
	{ "Cook", "Berries on top. Turn when bubbles open, about 2 minutes." },
}

return mod {
	tab = { title = "Pancakes", icon = "cooking-pot", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.people = state.people or 4
		state.done = state.done or { ["1"] = true, ["2"] = true }
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.people and tonumber(msg.value) then
			state.people = tonumber(msg.value)
		elseif msg.step then
			state.done[msg.step] = not state.done[msg.step] or nil
		end
	end,
	view = function(state)
		local needs = { style = { gap = 0 } }
		for _, need in NEEDS do
			local amount = need[2] * state.people
			local shown = if amount % 1 == 0 then string.format("%d", amount) else string.format("%.1f", amount)
			table.insert(needs, ui.row { align = "center", style = { padding = { 11, 0 }, border = "bottom", border_color = "#ffffff1f" },
				ui.text { need[1], style = { color = "#ffe9cf" } }, ui.spacer(),
				ui.text { if need[3] == "" then shown else `{shown} {need[3]}`, weight = "semibold", style = { color = "#ffffff" } } })
		end
		local steps = { grow = true, style = { gap = 26 } }
		for index, step in STEPS do
			local key = tostring(index)
			local done = state.done[key] == true
			table.insert(steps, ui.row { style = { gap = 14 },
				task_check { state = if done then "done" else "open", msg = { step = key } },
				ui.column { grow = true, style = { gap = 4 },
					ui.text { step[1], size = "large", weight = "semibold", tone = if done then "muted" else nil },
					ui.text { step[2], tone = "muted", wrap = true } } })
		end
		return ui.row { grow = true,
			ui.column { width = 330, style = { padding = 32, gap = 26, gradient = "160deg, #8a4b1c, #4a2210" },
				ui.column { style = { gap = 6 },
					ui.text { "Blueberry pancakes", size = "headline", weight = "semibold", style = { color = "#ffffff" } },
					ui.text { `{state.people * 3} pancakes, 25 minutes`, style = { color = "#ffd9ad" } } },
				slider { label = "People", value = state.people, min = 1, max = 10, width = 266, change = { people = true } },
				ui.column(needs) },
			ui.column { grow = true, scroll = true, style = { padding = { 36, 36 }, gap = 28 },
				ui.text { "Steps", size = "title", weight = "semibold" },
				ui.column(steps) },
		}
	end,
}
