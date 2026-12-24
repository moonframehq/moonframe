return mod {
	tab = { title = "Crumb", icon = "globe", props = { chat = "right", width = 360 } },
	agents = true,
	view = function()
		return ui.vsplit {
			id = "crumb-page-and-shell",
			ui.pane { gap = "none", ui.browser { id = "crumb-page", url = "http://localhost:8123/" } },
			ui.pane {
				size = 160,
				gap = "none",
				fixed = true,
				ui.terminal { id = "shell", cwd = "{home}/Projects/crumb" },
			},
		}
	end,
}
