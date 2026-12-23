-- What an agent's session says between the messages: a notice, whose details
-- fold out, or the line where another agent took the conversation over.

type Props = {
	key: string?,
	row: any,
	icon: any,
	open: boolean?,
}

return component {
	title = "Chat Notice",
	category = "Data",
	icon = "info",
	description = "A notice of an agent's session (info, warning or error, with details that fold out), or the divider where another agent took over.",
	when = "A `notice` or `handoff` row in an agent conversation of your own; `agent-chat` draws it already. For a message of the app itself use `banner`.",
	props = {
		["key"] = "the row's key, so it stays in place as others arrive",
		["row"] = "the row of a chat view: { type = \"notice\", key, level, text, details? } or { type = \"handoff\", key, text }",
		["icon"] = "the icon of the agent a handoff went to",
		["open"] = "the details show; a click on a notice with any sends `{ fold = row.key }`",
	},
	styles = {
		[".agent-chat-notice"] = { color = "muted-foreground", radius = 8, padding = { 6, 10 }, background = "muted" },
		[".agent-chat-notice:warning"] = { color = "warning" },
		[".agent-chat-notice:error"] = { color = "danger" },
		[".agent-chat-notice-details"] = { font = "mono", color = "muted-foreground" },
		[".agent-chat-handoff"] = { color = "muted-foreground", padding = { 4, 0 } },
		[".agent-chat-handoff-line"] = { background = "border" },
	},
	example = { row = { type = "notice", key = "e1", level = "warning", text = "The agent restarted", details = "exit status 1" }, open = true },

	build = function(props: Props)
		local row = props.row
		if row.type == "handoff" then
			return ui.row {
				key = props.key,
				class = "agent-chat-handoff",
				gap = "small",
				align = "center",
				ui.column { class = "agent-chat-handoff-line", grow = true, height = 1 },
				ui.icon { name = (props.icon or "bot") :: any, size = "small" },
				ui.text { row.text, size = "small" },
				ui.column { class = "agent-chat-handoff-line", grow = true, height = 1 },
			}
		end
		local open = props.open == true
		return ui.column {
			key = props.key,
			class = "agent-chat-notice",
			state = row.level,
			gap = "small",
			ui.row {
				gap = "small",
				msg = (row.details and { fold = row.key }) :: any,
				ui.icon { name = if row.level == "info" then "info" else "triangle-alert", size = "small" },
				ui.column { grow = true, ui.text { row.text, size = "small", wrap = true } },
				row.details and ui.icon { name = if open then "chevron-down" else "chevron-right", size = "small" },
			},
			open and row.details and ui.text { row.details, size = "small", wrap = true, class = "agent-chat-notice-details" },
		}
	end,
}
