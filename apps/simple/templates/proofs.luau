local slider = use "slider"
local segmented = use "segmented"
local covers = {
	{ name = "Night", paper = "#192341", ink = "#b1d2ff", mark = "#fb9462" },
	{ name = "Day", paper = "#ffeaca", ink = "#403336", mark = "#b22949" },
	{ name = "Mist", paper = "#c5e0cc", ink = "#174943", mark = "#458683" },
}

return mod<<any>> {
	tab = { title = "Proof gallery", icon = "palette", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { pick = 1, radius = 36, inset = 22, title = "LOW TIDE", notes = {} } end,
	update = function(state, msg)
		if msg.pick then state.pick = msg.pick
		elseif msg.radius then state.radius = msg.value
		elseif msg.inset then state.inset = msg.value
		elseif msg.title then state.title = msg.value
		elseif msg.note then state.notes[msg.note] = msg.value end
	end,
	view = function(state)
		local options: { any } = {}
		for i, cover in covers do
			table.insert(options, { id = tostring(i), label = cover.name, msg = { pick = i } })
		end
		local cover = covers[state.pick]
		return ui.column { grow = true, scroll = true, padding = "large", gap = "normal",
			ui.text { "Cover proofs · Demo", weight = "semibold", size = "title" },
			segmented { selected = tostring(state.pick), options = options },
			ui.column { style = { background = cover.paper, padding = state.inset, height = 230, radius = 8 }, justify = "between",
				ui.text { state.title, style = { color = cover.ink }, size = "display", weight = "bold", truncate = true },
				ui.row { align = "end", ui.column { style = { background = cover.mark, radius = state.radius, width = 90, height = 90 } },
					ui.spacer(), ui.text { "FIELD RECORDINGS   /   03", size = "small", style = { color = cover.ink } } },
			},
			ui.input { id = "title", value = state.title, change = { title = true } },
			slider { label = "Corner radius", width = 280, min = 0, max = 45, step = 1, value = state.radius, change = { radius = true } },
			slider { label = "Inset", width = 280, min = 8, max = 36, step = 1, value = state.inset, change = { inset = true } },
			ui.input { id = cover.name, value = state.notes[cover.name] or "", placeholder = `Press notes for {cover.name}`, change = { note = cover.name } },
		}
	end,
}
