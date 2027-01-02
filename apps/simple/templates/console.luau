-- What your services report: builds, alerts and messages, as a console. It is
-- live: connect them in Settings, Connections, and allow this window once.
-- `only = "/main"` keeps the main branches; `look = "side"` is a narrow panel
-- and "board" everything watched. For one of your own, copy the component's
-- file here and change what it draws.
local console_window = use "console-window"

return mod {
	tab = { title = "Console", icon = "square-terminal", props = { chat = "right", width = 340 } },

	view = function(_state: any, app: any): Element
		return ui.column {
			grow = true,
			gap = "none",
			console_window { id = "console", look = "page", clock = app.clock },
		}
	end,
}
