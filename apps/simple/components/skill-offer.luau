-- The card over a chat's message box, once the user has made a plugin: it
-- offers to teach their agents outside Simple to build plugins too. The
-- `agent_skill` provider says when (`offer`; or `update`, as the skill changed
-- since the user edited their copy of it), and either answer is for good;
-- Settings, General, keeps the choice (components/skill-setting).

type Props = { id: string?, skill: any }

return component {
	title = "Skill Offer",
	category = "Simple",
	icon = "sparkles",
	description = "One card that offers Simple's plugin-building skill to Claude Code, Codex and other agents, or says it changed since the user edited their copy.",
	when = "Over a chat's message box. It draws nothing without an offer.",
	props = {
		["skill"] = "`app.agent_skill`",
	},
	styles = {
		[".skill-offer"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 10, 12 }, gap = 12 },
	},
	example = { skill = { offer = true, places = { { id = "claude" }, { id = "agents" } } } },

	-- It keeps nothing: this mounts it, as a chat takes only what is mounted
	-- over its box.
	update = function(state: any)
		return state
	end,

	build = function(props: Props)
		local skill = props.skill
		if not (skill and (skill.offer or skill.update)) then
			return ui.row { width = 0, shrink = false }
		end
		-- Those without it for an offer, the edited ones for an update.
		local ids: { string } = {}
		for _, place in skill.places or {} do
			if (if skill.offer then place.state ~= "installed" else place.changed) then
				table.insert(ids, place.id)
			end
		end
		return ui.row {
			class = "skill-offer",
			align = "center",
			ui.icon { name = "sparkles", tone = "accent" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { if skill.offer then "Build plugins from Claude Code and Codex too?" else "The plugin-building skill has changed", weight = "medium", wrap = true },
				ui.text { if skill.offer then "Adds a skill to ~/.claude/skills and ~/.agents/skills." else "You edited your copy, so Simple left it alone. Replace moves yours aside.", size = "small", tone = "muted", wrap = true },
				skill.error and ui.text { skill.error, size = "small", tone = "danger", wrap = true },
			},
			ui.button { if skill.offer then "Not now" else "Keep mine", small = true, variant = "ghost", to = "provider:agent_skill", msg = if skill.offer then { decline = true } else { keep = true } },
			ui.button { if skill.offer then "Install" else "Replace", small = true, variant = "primary", to = "provider:agent_skill", msg = if skill.offer then { install = ids } else { replace = ids } },
		}
	end,
}
