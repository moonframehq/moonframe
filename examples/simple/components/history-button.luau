-- The button of Earlier Chats, with how many of the user's chats are unread,
-- or a dot while only examples are.

local count_bubble = use "count-bubble"
local icon_button = use "icon-button"

type Props = { open: boolean?, unread: number?, examples: any }

return component {
	title = "History Button",
	category = "Simple",
	icon = "history",
	description = "Opens Earlier Chats, and says how many chats wait to be read there.",
	when = "Simple's shell only: it hears `history`.",
	props = {
		["open"] = "Earlier Chats shows",
		["unread"] = "how many of the user's own chats are unread",
		["examples"] = "`app.chat.examples`",
	},
	styles = { [".unread-dot"] = { background = "accent", radius = 4 } },
	example = { unread = 2 },

	build = function(props: Props)
		local unread, examples = props.unread or 0, props.examples
		local dot = unread == 0 and examples and not examples.hidden and (examples.unread or 0) > 0
		return ui.row {
			hug = true,
			shrink = false,
			icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = props.open, msg = "history" },
			unread > 0 and count_bubble { count = unread, float = { top = -5, right = -5 } },
			dot and ui.row { class = "unread-dot", width = 8, height = 8, float = { top = 2, right = 2 } },
		}
	end,
}
