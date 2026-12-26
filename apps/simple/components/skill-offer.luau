-- The card over a chat's message box, once the user has made a plugin: it
-- offers to teach their agents outside Simple to build plugins too. The
-- `agent_skill` provider says when (`offer`), and either answer is for good;
-- Settings, General, keeps the choice (components/skill-setting).

type Props = { id: string?, skill: any }

return component {
	title = "Skill Offer",
	category = "Simple",
	icon = "sparkles",
	description = "One card that offers Simple's plugin-building skill to Claude Code, Codex and other agents.",
	when = "Over a chat's message box, drawn once its agent's turn ended: as it is mounted it asks `provider:agent_skill` to look for a plugin the user made, so give it a new `id` for each turn. It draws nothing without an offer.",
	props = {
		["skill"] = "`app.agent_skill`",
	},
	styles = {
		[".skill-offer"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 10, 12 }, gap = 12 },
	},
	example = { skill = { offer = true, places = { { id = "claude" }, { id = "agents" } } } },

	-- The turn that just ended may have linked a plugin.
	init = function(_: any, _: Props)
		return {}, { { to = "provider:agent_skill", msg = { look = true } } }
	end,

	-- Without one it would be no instance of its own, and `init` never run.
	update = function(state: any)
		return state
	end,

	build = function(props: Props)
		local skill = props.skill
		if not (skill and skill.offer) then
			return ui.row { width = 0, shrink = false }
		end
		local all: { string } = {}
		for _, place in skill.places or {} do
			table.insert(all, place.id)
		end
		return ui.row {
			class = "skill-offer",
			align = "center",
			ui.icon { name = "sparkles", tone = "accent" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { "Build plugins from Claude Code and Codex too?", weight = "medium", wrap = true },
				ui.text { "Adds a skill to ~/.claude/skills and ~/.agents/skills.", size = "small", tone = "muted", wrap = true },
				skill.error and ui.text { skill.error, size = "small", tone = "danger", wrap = true },
			},
			ui.button { "Not now", small = true, variant = "ghost", to = "provider:agent_skill", msg = { decline = true } },
			ui.button { "Install", small = true, variant = "primary", to = "provider:agent_skill", msg = { install = all } },
		}
	end,
}
