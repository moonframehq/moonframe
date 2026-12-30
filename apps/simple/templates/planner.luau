local progress = use "progress"
local segmented = use "segmented"

return mod<<any>> {
	tab = { title = "Week planner", icon = "calendar", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { day = "Mon", new = "", notes = {}, tasks = {
			{ day = "Mon", title = "09:30 · Studio standup", done = true },
			{ day = "Mon", title = "Reserve the print room" },
			{ day = "Wed", title = "14:00 · Press check" },
			{ day = "Fri", title = "Send exhibition invites" },
		} }
	end,
	update = function(state, msg)
		if msg.select then state.day = msg.select
		elseif msg.toggle then
			local task = state.tasks[msg.toggle]
			task.done = not task.done
		elseif msg.note then state.notes[msg.note] = msg.value
		elseif msg.add and string.find(state.new, "%S") then
			table.insert(state.tasks, { day = state.day, title = state.new })
			state.new = ""
		elseif msg.msg == "new" then state.new = msg.value end
	end,
	view = function(state)
		local days, rows, done = {}, {} :: { any }, 0
		for _, day in { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" } do
			table.insert(days, { label = day })
		end
		for i, task in state.tasks do
			if task.day ~= state.day then continue end
			if task.done then done += 1 end
			table.insert(rows, ui.button { task.title, variant = "ghost", icon = if task.done then "circle-check" else "circle", msg = { toggle = i } })
		end
		return ui.column { padding = "large", scroll = true, grow = true, gap = "normal",
			ui.text { "Studio week · Demo", size = "title", weight = "semibold" },
			segmented { options = days, selected = state.day, small = true },
			progress { value = done / math.max(1, #rows), label = `{done} of {#rows} finished` },
			ui.column { gap = "small", table.unpack(rows) },
			ui.row { ui.input { id = "task", placeholder = "New task", value = state.new, change = "new", submit = { add = true }, grow = true },
				ui.button { "Add", msg = { add = true } } },
			ui.divider(),
			ui.text { "Daily notes", weight = "medium" },
			ui.input { id = state.day, multiline = true, value = state.notes[state.day] or "", change = { note = state.day } },
		}
	end,
}
