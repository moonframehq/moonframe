-- Who gets a variable or a key, on its row in Settings.

local chat_picks: any = use "chat-picks" {}
local pill = use "pill"

type Props = { scope: any }

return component {
	title = "Given To Pill",
	category = "Simple",
	icon = "globe",
	description = "Who gets a variable or a key: everywhere, a folder, or some agents.",
	when = "Simple's Environment and Security settings only. `given-to-field` changes it.",
	props = {
		["scope"] = "a variable's `scope` in `app.env`",
	},
	example = { scope = { kind = "agents", agents = { "claude" } } },

	build = function(props: Props)
		local scope = props.scope
		if scope.kind == "folder" then
			return pill { label = scope.folder, icon = "folder" }
		elseif scope.kind == "agents" then
			return pill { label = `Only {chat_picks.agent_labels(scope.agents or {})}`, icon = "bot" }
		end
		return pill { label = "Everywhere", icon = "globe", tone = "warning", tooltip = "Every terminal and agent gets it" }
	end,
}
