-- Has the `chat` provider start an agent ahead of a chat's first prompt, as
-- it is first drawn, and draws nothing. A view can't send, so a chat that
-- wants another agent draws one with another `id`.

type Props = { id: string, agent: string?, start: any, to: string? }

return component {
	title = "Chat Warm",
	category = "Data",
	icon = "zap",
	description = "Starts a coding agent ahead of a chat's first prompt, as it is first drawn, so that prompt does not wait for it; draws nothing.",
	when = "`agent-chat` draws it with `warm = true`; use it beside a composer of your own that starts chats on the `chat` provider.",
	props = {
		["id"] = "names what is started: with another agent or setting, another id",
		["agent"] = "the agent (default the provider's)",
		["start"] = "what the `start` will ask for: `cwd`, `mode`, `settings`, `auto_accept`; only one that asks for the same takes it",
		["to"] = "where it is sent (default \"provider:chat\")",
	},
	example = { id = "example", agent = "claude", to = "parent" },

	init = function(previous: any, props: Props)
		local msg = table.clone(props.start or {})
		msg.warm = props.agent or ""
		return previous or {}, { { to = props.to or "provider:chat", msg = msg } }
	end,

	update = function(state)
		return state
	end,

	build = function()
		return ui.row { height = 0, shrink = false }
	end,
}
