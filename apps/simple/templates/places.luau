-- A small supplied place index. The map starts at these pins, never at GPS.
local explorer = use "map-explorer"

return mod {
	tab = { title = "Paris on foot", icon = "map-pin", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return explorer {
			id = "paris", title = "Sample Paris guide",
			places = {
				{ id = "louvre", name = "Louvre", category = "Museum", lat = 48.8606, lon = 2.3376, note = "Meet in the courtyard." },
				{ id = "royal", name = "Palais Royal", category = "Garden", lat = 48.8651, lon = 2.3371 },
				{ id = "tuileries", name = "Tuileries", category = "Garden", lat = 48.8635, lon = 2.3275 },
				{ id = "orsay", name = "Musée d’Orsay", category = "Museum", lat = 48.86, lon = 2.3266 },
			},
			guides = {
				{ name = "Gardens", places = { "royal", "tuileries" } },
				{ name = "Museums", places = { "louvre", "orsay" } },
			},
		}
	end,
}
