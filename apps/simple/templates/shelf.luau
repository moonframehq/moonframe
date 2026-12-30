-- Collect a card in Board or Reading list, or turn it into a task.
local shelf = use "desktop-shelf"

return mod {
	tab = { title = "Field desk", icon = "layers", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return shelf {
			id = "field", title = "Field desk · Sample",
			items = {
				{ id = "walk", label = "Dawn sound walk", kind = "note", origin = "Notebook",
					text = "Meet at the south pier before sunrise. Bring the windscreen and two spare batteries." },
				{ id = "tide", label = "Tide tables", kind = "link", origin = "Bookmarks", text = "https://tidesandcurrents.noaa.gov/" },
				{ id = "pier", label = "South pier.wav", kind = "audio", origin = "Recorder", text = "Field recording · 02:16" },
				{ id = "map", label = "Walking route.pdf", kind = "document", origin = "Survey", text = "Take the low trail past the boathouse." },
				{ id = "birds", label = "Bird count", kind = "note", origin = "Notebook", text = "Record the number of terns on each piling." },
				{ id = "print", label = "Contact sheet.png", kind = "image", origin = "Darkroom", state = "offline" },
			},
		}
	end,
}
