-- The guarded media library owns file selection and playback. Keep listening
-- notes local and separate from the demo annotations.
local library = use "media-library"
local segmented = use "segmented"
local slider = use "slider"
local items = {
	{ name = "Harbor bell", kind = "Audio", artist = "Lake Trio", duration = 230 },
	{ name = "Salt air", kind = "Audio", artist = "Field recording", duration = 94 },
	{ name = "Last crossing", kind = "Films", artist = "S. Kwon", duration = 3200 },
	{ name = "After the rain", kind = "Films", artist = "J. Cruz", duration = 2280 },
}
local function clock(seconds: number)
	return string.format("%d:%02d", math.floor(seconds / 60), seconds % 60)
end

return mod<<any>> {
	tab = { title = "Media library", icon = "headphones", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { tab = "Audio", pick = 1, queue = {}, position = {}, notes = {} } end,
	update = function(state, msg)
		if msg.listen then state.listen = not state.listen
		elseif msg.name then state.recording = msg.value
		elseif msg.memo then
			state.memos = state.memos or {}
			state.memos[state.recording or ""] = msg.value
		elseif msg.select then state.tab, state.pick = msg.select, nil
		elseif msg.pick then state.pick = msg.pick
		elseif msg.seek then state.position[msg.seek] = msg.value
		elseif msg.note then state.notes[msg.note] = msg.value
		elseif msg.queue then
			state.queue[msg.queue] = not state.queue[msg.queue]
			if state.tab == "Queue" then state.pick = nil end
		end
	end,
	view = function(state)
		local recording = state.recording or ""
		local notebook = ui.column { gap = "small",
			ui.input { id = "recording", placeholder = "Recording name", value = recording, change = { name = true } },
			ui.input { id = "memo", placeholder = "Listening notes", value = (state.memos or {})[recording] or "", change = { memo = true } },
			ui.row { ui.button { if state.listen then "Sample bookmarks" else "Open player", msg = { listen = true } },
				ui.text { "Use Audio Studio for the measured waveform.", tone = "muted", wrap = true } },
		}
		if state.listen then
			return ui.column { grow = true, padding = "normal", notebook, library { id = "wav", title = "Recordings" } }
		end
		local rows: { any } = {}
		for i, item in items do
			if state.tab ~= item.kind and not (state.tab == "Queue" and state.queue[item.name]) then continue end
			table.insert(rows, ui.row { msg = { pick = i }, padding = "normal", align = "center",
				style = { radius = 8, background = if i == state.pick then "secondary" else "background" },
				ui.icon { name = if item.kind == "Films" then "film" else "music" },
				ui.column { ui.text { item.name, weight = "medium" }, ui.text { item.artist, tone = "muted" } },
				ui.spacer(), ui.text { clock(item.duration) },
			})
		end
		local i = state.pick
		local item = items[i]
		return ui.column { grow = true, scroll = true, padding = "large", gap = "normal",
			notebook, ui.divider(),
			ui.text { "Demo library · Bookmarks only", weight = "semibold", size = "title" },
			segmented { selected = state.tab, options = { { label = "Audio" }, { label = "Films" }, { label = "Queue" } } },
			ui.column { table.unpack(rows) }, ui.divider(),
			if item then ui.column { gap = "normal",
				ui.text { item.name, weight = "semibold" },
				slider { label = `Bookmark · {clock(state.position[item.name] or 0)}`, min = 0, max = item.duration, step = 1, unit = " s", width = 300,
					value = state.position[item.name] or 0, change = { seek = item.name } },
				ui.input { id = `note-{i}`, value = state.notes[item.name] or "", placeholder = "Notes", change = { note = item.name } },
				ui.button { if state.queue[item.name] then "Remove from queue" else "Add to queue", msg = { queue = item.name } },
			} else ui.text { if #rows == 0 then "Your queue is empty" else "Select a title to add a bookmark", tone = "muted" },
		}
	end,
}
