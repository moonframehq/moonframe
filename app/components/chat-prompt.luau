-- What the user sent an agent, at the right of the conversation: the words
-- in a bubble, and under it the files that went along, the guest who wrote
-- it, and a mark when the app sent context of its own with it.

type Props = {
	key: string?,
	text: string,
	files: { string }?,
	guest: string?,
	context: boolean?,
	auto: boolean?,
	poke: string?,
}

return component {
	title = "Chat Prompt",
	category = "Data",
	icon = "message-square",
	description = "A prompt the user sent an agent: a bubble at the right with its files, the guest who wrote it, and whether context went along.",
	when = "A user's row in an agent conversation of your own; `agent-chat` draws it already. For messages between people use `message-row`.",
	props = {
		["key"] = "the row's key, so it stays in place as others arrive",
		["text"] = "the words",
		["files"] = "names of the files sent with it",
		["guest"] = "who wrote it, when not the user",
		["context"] = "the app sent context of its own with it",
		["auto"] = "Auto sent it, not the user",
		["poke"] = "the plugin that woke the chat with it, for another agent",
	},
	styles = {
		[".chat-prompt"] = { background = "secondary", radius = 14, padding = { 8, 14 } },
		[".chat-prompt-file"] = { background = "muted", radius = 6, padding = { 2, 8 } },
		[".chat-prompt-guest"] = { background = "accent/10", color = "accent", radius = 6, padding = { 2, 8 } },
		[".chat-prompt-context"] = { color = "muted-foreground" },
	},
	example = { text = "What changed in this file?", files = { "main.rs" }, context = true },

	build = function(props: Props)
		local chips: { any } = {}
		if props.guest then
			table.insert(chips, ui.row {
				class = "chat-prompt-guest",
				gap = "small",
				align = "center",
				hug = true,
				ui.icon { name = "user", size = "small" },
				ui.text { `{props.guest} · guest`, size = "small" },
			})
		end
		if props.auto then
			table.insert(chips, ui.row {
				class = "chat-prompt-context",
				gap = "small",
				align = "center",
				hug = true,
				ui.icon { name = "chevrons-right", size = "small" },
				ui.text { "Sent by Auto", size = "small" },
			})
		end
		if props.poke then
			table.insert(chips, ui.row {
				class = "chat-prompt-guest",
				gap = "small",
				align = "center",
				hug = true,
				ui.icon { name = "bell", size = "small" },
				ui.text { `Poke from {props.poke}, not you`, size = "small" },
			})
		end
		for _, name in props.files or {} do
			table.insert(chips, ui.row {
				class = "chat-prompt-file",
				gap = "small",
				align = "center",
				hug = true,
				ui.icon { name = "paperclip", size = "small" },
				ui.text { name, size = "small" },
			})
		end
		return ui.column {
			key = props.key,
			self_align = "end",
			max_width = 560,
			gap = "small",
			ui.column {
				class = "chat-prompt",
				ui.text { props.text, wrap = true },
			},
			(#chips > 0 or props.context) and ui.row {
				gap = "small",
				justify = "end",
				wrap = true,
				props.context and ui.icon {
					name = "layers",
					size = "small",
					class = "chat-prompt-context",
					tooltip = "Sent with the app's context",
				},
				table.unpack(chips),
			},
		}
	end,
}
