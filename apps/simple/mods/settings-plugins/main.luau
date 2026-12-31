-- Settings, Plugins: the skill for agents outside Simple
-- (components/skill-setting). Drawn above the plugin list in Settings → Plugins
-- (not as its own navigation entry). The `agent_skill` provider takes changes
-- only from this mod and the shell, so it is `guarded`.

local skill_setting = use "skill-setting"

return mod {
	title = "Plugins",
	region = "settings",
	guarded = true,
	agents = { view = "ask" },
	tab = { title = "Plugins", icon = "layout-dashboard" },
	styles = {
		[".plugins-skill"] = {
			padding = { 0, 0, 8, 0 },
			border = "bottom",
			border_color = "border",
		},
	},

	view = function(_, app)
		if not (app.agent_skill and app.agent_skill.available) then
			return ui.column {}
		end
		return ui.column {
			class = "plugins-skill",
			shrink = false,
			skill_setting { id = "skill", skill = app.agent_skill },
		}
	end,
}
