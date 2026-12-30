-- Links point to titles in this notebook. Only the first mount seeds notes.
local knowledge = use "knowledge-base"

return mod {
	tab = { title = "Field notes", icon = "notebook", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return knowledge {
			id = "notebook", title = "Field notes · Sample",
			notes = {
				{ title = "Coast survey", body = "## Field guide\n\nCompare [[Tide pools]] with [[Dunes]].\n\n- [ ] Schedule a second visit\n\n#survey" },
				{ title = "Tide pools", body = "Look under the shaded ledges. Bring the waterproof camera.\n\n#survey #shore" },
				{ title = "Dunes", body = "Photograph the wind patterns. Return via [[Tide pools]].\n\n#shore" },
			},
		}
	end,
}
