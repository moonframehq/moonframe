-- Picks who gets a variable or a key: everywhere, a folder, or some agents.

local chat_picks: any = use "chat-picks" {}
local chips = use "chips"
local segmented = use "segmented"

type Props = { id: string, scope: any, agents: { string }?, [number]: any }

local AGENTS = { "claude", "codex" }

-- `scope` with `agent` added, or taken off.
local function toggled(scope: any, agent: string): any
	local agents: { string } = {}
	for _, other in scope.agents or {} do
		if other ~= agent then
			table.insert(agents, other)
		end
	end
	if #agents == #(scope.agents or {}) then
		table.insert(agents, agent)
	end
	table.sort(agents)
	return { kind = "agents", folder = scope.folder, agents = agents }
end

return component {
	title = "Given To Field",
	category = "Simple",
	icon = "globe",
	description = "Picks who gets a variable or a key: everywhere, a folder, or some agents.",
	when = "Simple's Environment and Security settings only. It sends `{ scope }`, the whole choice, and `{ field = \"folder\", value }` as a folder is typed.",
	props = {
		["id"] = "the folder input's id",
		["scope"] = "the choice so far, as a variable's `scope` in `app.env`",
		["agents"] = "the agents to offer, `app.chat.agents`",
		["[child]"] = "what else its first line ends with",
	},
	example = { id = "folder", scope = { kind = "agents", agents = { "claude" } } },

	build = function(props: Props)
		local scope = props.scope
		local selected: { string } = scope.agents or {}
		local offered = props.agents or AGENTS
		local agents: { any } = {}
		for _, agent in offered do
			table.insert(agents, { id = agent, label = chat_picks.agent_label(agent), icon = chat_picks.agent_icon(agent), msg = { scope = toggled(scope, agent) } })
		end
		for _, agent in selected do
			if not table.find(offered, agent) then
				table.insert(agents, { id = agent, label = `{chat_picks.agent_label(agent)} (unavailable)`, msg = { scope = toggled(scope, agent) } })
			end
		end
		local kinds: { any } = {}
		for _, kind in { { id = "everywhere", label = "Everywhere" }, { id = "folder", label = "A folder" }, { id = "agents", label = "Some agents" } } do
			table.insert(kinds, { id = kind.id, label = kind.label, msg = { scope = { kind = kind.id, folder = scope.folder, agents = scope.agents } } })
		end
		return ui.column {
			gap = "small",
			ui.row {
				gap = "normal",
				align = "center",
				ui.text { "Given to", size = "small", tone = "muted" },
				segmented { small = true, selected = scope.kind, options = kinds },
				ui.row { grow = true },
				props[1],
			},
			scope.kind == "folder" and ui.input { id = props.id, value = scope.folder or "", placeholder = "~/code/project", mono = true, change = { field = "folder" } },
			scope.kind == "agents" and chips { chips = agents, selected = selected },
		}
	end,
}
