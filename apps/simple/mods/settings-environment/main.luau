-- Settings, Environment: the variables and secrets Simple's terminals and
-- agents start with. `region = "settings"` makes it a page of the app's
-- Settings window. The `env` provider takes changes only from it, so it is
-- `guarded`: no agent clicks here, and none is offered a command to change
-- them, as what one sets another program reads.

local simple_environment = use "simple-environment"

return mod {
	title = "Environment",
	region = "settings",
	order = 2,
	guarded = true,
	tab = { title = "Environment", icon = "variable" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	view = function(_, app)
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			if app.env
				then simple_environment { id = "page", env = app.env, agents = app.chat and app.chat.agents }
				else ui.text { "This build keeps no environment variables.", tone = "muted" },
		}
	end,
}
