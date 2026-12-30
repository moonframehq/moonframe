-- A metadata catalogue. Add audio by choosing files in the library.
local library = use "media-library"

return mod {
	tab = { title = "Sample albums", icon = "music", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return library {
			id = "music", title = "Sample albums",
			items = {
				{ id = "bell", kind = "track", title = "Harbor bell", artist = "Lake Trio", album = "Tide table", track = 1, duration = 230 },
				{ id = "tide", kind = "track", title = "Spring tide", artist = "Lake Trio", album = "Tide table", track = 2, duration = 179 },
				{ id = "salt", kind = "track", title = "Salt air", artist = "Field Station", album = "Coast survey", track = 1, duration = 94 },
			},
		}
	end,
}
