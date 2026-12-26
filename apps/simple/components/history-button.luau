-- The button of Earlier Chats, with how many of the user's own chats are
-- unread. Unread examples are marked on the Examples row there, not here.

local count_bubble = use "count-bubble"
local icon_button = use "icon-button"

type Props = { open: boolean?, unread: number? }

return component {
	title = "History Button",
	category = "Simple",
	icon = "history",
	description = "Opens Earlier Chats, and says how many chats wait to be read there.",
	when = "Simple's shell only: it hears `history`.",
	props = {
		["open"] = "Earlier Chats shows",
		["unread"] = "how many of the user's own chats are unread",
	},
	example = { unread = 2 },

	build = function(props: Props)
		local unread = props.unread or 0
		return ui.row {
			hug = true,
			shrink = false,
			icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = props.open, msg = "history" },
			unread > 0 and count_bubble { count = unread, float = { top = -5, right = -5 } },
		}
	end,
}
