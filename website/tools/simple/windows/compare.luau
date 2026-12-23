local slider = use "slider"

-- Every score starts in the middle: they are yours to give.
local OPTIONS = {
	{ key = "a", name = "First one" },
	{ key = "b", name = "Second one" },
}
local MATTERS = {
	{ key = "cost", label = "Easy on money" },
	{ key = "effort", label = "Easy to do" },
	{ key = "joy", label = "How much I want it" },
}
local WIDTH = ({ 300, 300, 216, 150 })[#OPTIONS] or 150

return mod {
	tab = { title = "Compare", icon = "scale", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.score = state.score or {}
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.score and tonumber(msg.value) then
			state.score[msg.score] = tonumber(msg.value)
		end
	end,
	view = function(state, app)
		local totals, best, ties = {}, -1, 0
		for _, option in OPTIONS do
			local sum = 0
			for _, item in MATTERS do
				sum += state.score[`{option.key}-{item.key}`] or 5
			end
			totals[option.key] = sum
			if sum > best then
				best, ties = sum, 1
			elseif sum == best then
				ties += 1
			end
		end
		local cards, winner = {}, ""
		for _, option in OPTIONS do
			local leads = totals[option.key] == best and ties == 1
			winner = if leads then option.name else winner
			local sliders = {}
			for _, item in MATTERS do
				local key = `{option.key}-{item.key}`
				table.insert(sliders, slider { label = item.label, value = state.score[key] or 5, min = 0, max = 10, width = WIDTH, change = { score = key } })
			end
			table.insert(cards, ui.column {
				width = WIDTH + 48,
				style = { padding = 24, gap = 22, radius = 14, background = "card", border = true, border_color = if leads then "accent" else "border" },
				ui.row { align = "center",
					ui.text { option.name, size = "title", weight = "semibold" },
					ui.spacer(),
					ui.text { tostring(totals[option.key]), size = "headline", weight = "semibold", tone = if leads then "accent" else "muted" },
				},
				table.unpack(sliders),
			})
		end
		return ui.column { grow = true, scroll = true, style = { padding = 36, gap = 28 },
			ui.text { if ties > 1 then "Too close to call" else `{winner} is ahead`, size = "headline", weight = "semibold" },
			ui.row { style = { gap = 20 }, table.unpack(cards) },
		}
	end,
}
