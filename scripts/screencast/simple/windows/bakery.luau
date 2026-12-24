local project_window = use "project-window"

return mod {
	tab = { title = "Crumb", icon = "code", props = { chat = "right", width = 350 } },
	agents = true,
	view = function()
		return ui.hsplit {
			ui.pane { min = 520, project_window { id = "crumb", path = "{home}/Projects/crumb", file = "index.html" } },
			ui.pane { size = 300, min = 280, ui.browser { id = "crumb-page", url = "http://localhost:8123/" } },
		}
	end,
}
