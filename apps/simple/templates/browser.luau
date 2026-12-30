local segmented = use "segmented"
local progress = use "progress"
local files = {
	{ folder = "Design", title = "Poster.pdf", mb = 18, preview = "Exhibition poster · 3 color separations, A2" },
	{ folder = "Design", title = "Proofs.zip", mb = 92, preview = "12 proofs · 2 cover variants" },
	{ folder = "Sound", title = "Pier.wav", mb = 64, preview = "Outdoor recording · stereo, 48 kHz" },
	{ folder = "Sound", title = "Mix.wav", mb = 106, preview = "Final mix · stereo, 48 kHz" },
}

return mod<<any>> {
	tab = { title = "Files", icon = "folder", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { folder = "Design", selected = 1, shelf = {} } end,
	update = function(state, msg)
		if msg.select then
			state.folder, state.selected = msg.select, nil
			for i, file in files do
				if file.folder == state.folder or (state.folder == "Shelf" and state.shelf[file.title]) then
					state.selected = i
					break
				end
			end
		elseif msg.pick then state.selected = msg.pick
		elseif msg.pin then
			state.shelf[msg.pin] = not state.shelf[msg.pin]
			if state.folder == "Shelf" then state.selected = nil end
		end
	end,
	view = function(state)
		local rows: { any } = {}
		local total = 0
		for i, file in files do
			if file.folder ~= state.folder and not (state.folder == "Shelf" and state.shelf[file.title]) then continue end
			total += file.mb
			table.insert(rows, ui.row { align = "center", padding = "small", msg = { pick = i },
				style = { background = if state.selected == i then "secondary" else "background", radius = 6 },
				ui.text { file.title, weight = "medium" }, ui.spacer(), progress { value = file.mb / 120, width = 100 }, ui.text { `{file.mb} MB` },
			})
		end
		local file = files[state.selected]
		return ui.column { grow = true, padding = "large", gap = "normal", scroll = true,
			ui.text { `Demo files · {total} MB`, size = "title", weight = "semibold" },
			segmented { selected = state.folder, options = { { label = "Design" }, { label = "Sound" }, { label = "Shelf" } } },
			ui.column { table.unpack(rows) }, ui.divider(),
			if file then ui.column { gap = "normal",
				ui.text { file.title, weight = "semibold" }, ui.text { file.preview, tone = "muted" },
				ui.button { if state.shelf[file.title] then "Remove from shelf" else "Add to shelf", msg = { pin = file.title } },
			} else ui.text { if #rows == 0 then "Add files from Design or Sound" else "Pick a file to preview" },
		}
	end,
}
