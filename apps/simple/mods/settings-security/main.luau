-- Settings, Security: the SSH and GPG keys made for agents, and the commits
-- that wait for the user. The `env` provider takes changes only from it and
-- Environment, so it is `guarded`: no agent clicks here, and none is offered
-- a command to change who gets a key.

local simple_security = use "simple-security"

return mod {
	title = "Security",
	region = "settings",
	order = 3,
	guarded = true,
	tab = { title = "Security", icon = "shield-check" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	view = function(_, app)
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			if app.env
				then simple_security { id = "page", env = app.env, agents = app.chat and app.chat.agents, hosts = app.window.platform ~= "windows" }
				else ui.text { "This build keeps no keys for agents.", tone = "muted" },
		}
	end,
}
