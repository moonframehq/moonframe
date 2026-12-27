local slider = use "slider"

local TRACKS = {
	{ id = "kick", name = "Kick", color = "#ff6b5e", hits = { 1, 4, 7, 11 } },
	{ id = "snare", name = "Snare", color = "#ffa94d", hits = { 5, 13, 16 } },
	{ id = "clap", name = "Clap", color = "#ffd84d", hits = { 5, 13 } },
	{ id = "hat", name = "Hi-hat", color = "#5ee0a0", hits = { 1, 3, 5, 7, 9, 10, 11, 13, 15 } },
	{ id = "open", name = "Open hat", color = "#4dc9ff", hits = { 8, 14 } },
	{ id = "tom", name = "Tom", color = "#7f8cff", hits = { 12, 15, 16 } },
	{ id = "bell", name = "Cowbell", color = "#d68bff", hits = { 3, 6, 9, 12 } },
}
local STEPS = 16

return mod {
	tab = { title = "Drum pattern", icon = "music", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.tempo = state.tempo or 96
		if not state.on then
			state.on = {}
			for _, track in TRACKS do
				for _, step in track.hits do
					state.on[`{track.id}-{step}`] = true
				end
			end
		end
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.hit then
			state.on[msg.hit] = not state.on[msg.hit] or nil
		elseif msg.tempo and tonumber(msg.value) then
			state.tempo = tonumber(msg.value)
		end
	end,
	view = function(state)
		local beats = { style = { gap = 7 }, ui.row { width = 76 } }
		for step = 1, STEPS do
			local beat = (step - 1) % 4 == 0
			table.insert(beats, ui.row { width = 34, justify = "center", style = { margin = { 0, 0, 0, if beat and step > 1 then 9 else 0 } },
				ui.text { if beat then tostring((step - 1) // 4 + 1) else "·", size = "small", tone = "muted" } })
		end
		local lines = { style = { gap = 10 }, ui.row(beats) }
		for _, track in TRACKS do
			local line = { align = "center", style = { gap = 7 }, ui.row { width = 76, ui.text { track.name, weight = "medium" } } }
			for step = 1, STEPS do
				local key = `{track.id}-{step}`
				table.insert(line, ui.row { width = 34, height = 52, msg = { hit = key },
					style = { radius = 8, margin = { 0, 0, 0, if step % 4 == 1 and step > 1 then 9 else 0 },
						background = if state.on[key] then track.color else `{track.color}1f` } })
			end
			table.insert(lines, ui.row(line))
		end
		return ui.column { grow = true, align = "center", justify = "center", style = { padding = 28, gap = 34 },
			ui.row { align = "center", width = 770,
				ui.column { style = { gap = 4 },
					ui.text { "Late bus", size = "headline", weight = "semibold" },
					ui.text { "One bar, sixteen steps", tone = "muted" } },
				ui.spacer(),
				slider { label = "Tempo", unit = " bpm", value = state.tempo, min = 60, max = 180, width = 240, change = { tempo = true } } },
			ui.column(lines),
		}
	end,
}
