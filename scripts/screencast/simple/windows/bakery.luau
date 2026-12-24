local project_window = use "project-window"

return mod {
	tab = { title = "Crumb", icon = "code", props = {
		chat = "right",
		width = 360,
		panes = { { id = "page", title = "Crumb", min = 700, width = 520, height = 620 } },
	} },
	agents = true,
	view = function(_state, _app, props)
		if props and props.pane == "page" then
			return ui.browser { id = "crumb-page", url = "http://localhost:8123/" }
		end
		return project_window { id = "crumb", path = "{home}/Projects/crumb", file = "index.html" }
	end,
}
