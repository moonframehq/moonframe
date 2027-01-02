-- What a wide composer has at the end of its line of settings: what the chat
-- used, then Stop and Send. They send `stop` and `send-draft` to the module
-- that draws them.

type Props = {
	usage: any,
	indicator: any,
	working: boolean?,
	accepts: boolean?,
}

return component {
	title = "Chat Actions",
	category = "Data",
	icon = "arrow-up",
	description = "The end of a chat composer's line of settings: the tokens and cost used, Stop while the agent works, and Send.",
	when = "`agent-chat` draws it; use it under the field of a chat of your own. In a small window `chat-box` has its own.",
	props = {
		["indicator"] = "an interactive context meter in place of the usage text",
		["usage"] = "a chat view's `usage`: { text = \"14.1k / 200k\", percent, cost? }",
		["working"] = "the agent works: Stop shows, and Send queues",
		["accepts"] = "false while nothing can be sent",
	},
	example = {
		working = true,
		usage = { text = "14.1k / 200k", percent = 7, cost = "$0.10" },
	},

	build = function(props: Props)
		local usage = props.usage
		return ui.row {
			class = "agent-chat-actions",
			gap = "small",
			align = "center",
			justify = "end",
			wrap = true,
			props.indicator or usage and ui.text {
				usage.text .. (if usage.cost then " · " .. usage.cost else ""),
				size = "small",
				tone = "muted",
				tooltip = `{usage.percent}% of the context window`,
			},
			props.working and ui.button { "Stop", icon = "square", small = true, variant = "outline", msg = "stop", tooltip = "Stop the turn (Esc)" },
			ui.button {
				icon = "arrow-up",
				small = true,
				variant = "primary",
				msg = "send-draft",
				disabled = props.accepts == false,
				tooltip = if props.working then "Queue it behind this turn (Enter)" else "Send (Enter)",
			},
		}
	end,
}
