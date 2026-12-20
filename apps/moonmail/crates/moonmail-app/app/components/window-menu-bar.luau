local function control(icon, label, command)
	return ui.row { class = "menu-window-control", width = 28, height = 28,
		align = "center", justify = "center", tooltip = label, command = command,
		ui.icon { name = icon },
	}
end

return component {
	title = "Window Menu Bar",
	example = {
		window = { titlebar = "hidden", maximized = false },
		shortcuts = {},
	},
	build = function(props)
		local window = props.window or {}
		return ui.row { class = "application-bar", height = 34, shrink = false, align = "center", drag = true,
			ui.row { grow = true, height = 32,
				ui.view { name = "application-menu", id = "application-menu", props = props.shortcuts or {} },
			},
			if window.titlebar == "hidden" then ui.row { style = { gap = 4 }, shrink = false,
				control("window-minimize", "Minimize", "minimize"),
				if window.maximized then control("window-restore", "Restore", "maximize")
				else control("window-maximize", "Maximize", "maximize"),
				control("window-close", "Close", "close-window"),
			} else nil,
		}
	end,
}
