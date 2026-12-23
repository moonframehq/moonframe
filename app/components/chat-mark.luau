-- The small marks between a chat's messages: how a turn ended, and a picture
-- someone sent.

type Props = { row: any }

return component {
	title = "Chat Mark",
	category = "Data",
	icon = "check",
	description = "One quiet line between a chat's messages: how a turn ended (done, stopped or failed), or that a picture was sent.",
	when = "A chat of your own on the `chat` provider; `agent-chat` draws it already. For a notice with words that fold use `chat-notice`.",
	props = {
		["row"] = "a chat view's row of type `turn` { key, text, end } or `image` { key, author }",
	},
	styles = {
		[".chat-mark"] = { color = "muted-foreground", padding = { 0, 2 } },
		[".chat-mark:cancelled"] = { color = "warning" },
		[".chat-mark:failed"] = { color = "danger" },
		[".chat-mark-picture"] = { background = "muted", radius = 6, padding = { 2, 8 } },
	},
	example = { row = { type = "image", key = "picture", author = "assistant" } },

	build = function(props: Props)
		local row = props.row
		if row.type == "image" then
			return ui.row {
				key = row.key,
				class = "chat-mark-picture",
				hug = true,
				self_align = if row.author == "user" then "end" else "start",
				gap = "small",
				ui.icon { name = "image", size = "small" },
				ui.text { "Picture", size = "small" },
			}
		end
		return ui.row {
			key = row.key,
			class = "chat-mark",
			state = row["end"],
			gap = "small",
			align = "center",
			ui.icon { name = if row["end"] == "done" then "check" else "circle-alert", size = "small" },
			ui.text { row.text, size = "small" },
		}
	end,
}
