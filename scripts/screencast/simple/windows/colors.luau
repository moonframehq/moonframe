local COLORS = {
	{ "Kiln", "#d9532c", "#ffffff", 3 }, { "Glaze", "#1f6f78", "#ffffff", 2 }, { "Clay", "#e8b48a", "#3a2417", 2 },
	{ "Porcelain", "#f6efe4", "#3a2417", 1.5 }, { "Ash", "#3b3a40", "#ffffff", 1.5 },
}

return mod {
	tab = { title = "Shop colors", icon = "palette", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.pick = state.pick or 1
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.pick then
			state.pick = msg.pick
		end
	end,
	view = function(state)
		local strip = { height = 330, style = { gap = 0 } }
		for index, color in COLORS do
			table.insert(strip, ui.column { width = 82 * color[4], height = 330, justify = "end", msg = { pick = index },
				style = { background = color[2], padding = 18, gap = 3 },
				ui.text { color[1], weight = "semibold", style = { color = color[3] } },
				ui.text { color[2], size = "small", style = { font = "mono", color = `{color[3]}b0` } } })
		end
		local back, front = COLORS[state.pick][2], COLORS[state.pick][3]
		return ui.column { grow = true, style = { gap = 0, background = "#f6efe4" },
			ui.row(strip),
			ui.row { grow = true, align = "center", justify = "center", style = { gap = 34, padding = 34 },
				ui.column { width = 330, style = { gap = 12 },
					ui.text { "Ember & Bowl", style = { size = 46, weight = "bold", color = "#3a2417" } },
					ui.text { "Stoneware, thrown and fired in Oakland.", size = "large", wrap = true, style = { color = "#3a2417b0" } },
					ui.row { ui.row { style = { background = back, radius = 20, padding = { 10, 20 } },
						ui.text { "See the bowls", weight = "semibold", style = { color = front } } } } },
				ui.column { width = 280, height = 220, justify = "end", style = { background = back, radius = 18, padding = 24, gap = 4 },
					ui.text { "Winter firing", size = "headline", weight = "semibold", style = { color = front } },
					ui.text { "Opens January 9", style = { color = `{front}c0` } } } },
		}
	end,
}
