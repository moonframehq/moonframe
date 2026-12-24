-- One of the user's chats, in Earlier Chats.

local icon_button = use "icon-button"

type Props = { chat: any, live: any, title: string, kind: string, reply: string?, icon: string?, window: boolean?, favorite: boolean?, selected: boolean? }

return component {
	title = "Past Row",
	category = "Simple",
	icon = "message-square",
	description = "A chat as a row of Earlier Chats: its name, what its window is, and how its last answer begins.",
	when = "Simple's shell only: it hears `{ open = chat }`, `{ favorite = id, on }` and `{ forget = id, window }`.",
	props = {
		["chat"] = "the chat, as the shell lists it",
		["live"] = "its record in `app.chat.chats`",
		["title"] = "its name",
		["kind"] = "what its window is, or `Chat`",
		["reply"] = "how its last answer begins",
		["icon"] = "its window's",
		["window"] = "it has a window",
		["favorite"] = "the user marked it",
		["selected"] = "the one shown",
	},
	example = { chat = { chat = "a" }, title = "Three days in Lisbon", kind = "Map", icon = "map", window = true, reply = "The map starts at your hotel." },

	build = function(props: Props)
		local id, live = props.chat.chat, props.live
		local working = live and live.status == "live" and live.view and live.view.status == "working"
		return ui.row {
			key = `past-{id}`,
			class = "past-row",
			shrink = false,
			align = "start",
			selected = props.selected == true,
			msg = { open = props.chat },
			ui.row {
				width = 22,
				height = 24,
				shrink = false,
				justify = "center",
				align = "center",
				ui.icon { name = (props.icon or "message-square") :: any, tone = if props.window then "accent" else "muted" },
			},
			ui.column {
				grow = true,
				gap = "none",
				ui.row {
					height = 24,
					align = "center",
					ui.text { props.title, truncate = true },
					ui.spacer(),
					working and ui.icon { name = "loader-circle", size = "small", spin = true },
					ui.text { props.kind, size = "small", tone = "muted" },
					icon_button {
						icon = if props.favorite then "star-fill" else "star",
						size = "small",
						tooltip = if props.favorite then "Remove from favorites" else "Add to favorites",
						tone = if props.favorite then "accent" else nil,
						msg = { favorite = id, on = not props.favorite },
					},
					icon_button { icon = "trash-2", size = "small", tooltip = "Delete this chat", msg = { forget = id, window = props.chat.window } },
				},
				props.reply and ui.text { props.reply, class = "past-reply", size = "small", tone = "muted", lines = 2 },
			},
		}
	end,
}
