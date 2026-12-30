-- Only sample catalogue metadata. No URLs, account tokens or private paths.
local library = use "media-library"

return mod {
	tab = { title = "Sample cinema", icon = "film", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return library {
			id = "cinema", title = "Sample cinema",
			items = {
				{ id = "crossing", kind = "film", title = "Last crossing", year = 2024, genre = "Documentary", duration = 3200,
					description = "An island ferry crew prepares for the final departure of the season." },
				{ id = "rain", kind = "film", title = "After the rain", year = 2025, genre = "Drama", duration = 4280 },
				{ id = "coast-a", kind = "episode", title = "Tide pools", show = "Shoreline", season = 1, episode = 1, duration = 1550 },
				{ id = "coast-b", kind = "episode", title = "Dunes", show = "Shoreline", season = 1, episode = 2, duration = 1490 },
			},
		}
	end,
}
