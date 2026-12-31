-- Only the user's unread chats mark Earlier Chats. Unread examples
-- have their own mark on the Examples row.

local count_bubble = use "count-bubble"
local icon_button = use "icon-button"

type Props = { open: boolean?, unread: number?, show_count: boolean? }

return component {
	title = "History Button",
	category = "Simple",
	icon = "history",
	description = "Opens Earlier Chats and marks unread chats with a dot or an optional count.",
	when = "Simple's shell only: it hears `history`.",
	props = {
		["open"] = "Earlier Chats shows",
		["unread"] = "how many of the user's own chats are unread",
		["show_count"] = "show the number in place of the dot",
	},
	styles = { [".unread-dot"] = { background = "accent", radius = 4 } },
	example = { unread = 2 },

	build = function(props: Props)
		local unread = props.unread or 0
		return ui.row {
			hug = true,
			shrink = false,
			icon_button { icon = "history", asks = false, size = "small", tooltip = "Earlier chats (⌘Y)", active = props.open, msg = "history" },
			if unread <= 0 then nil
				elseif props.show_count then count_bubble { count = unread, float = { top = -5, right = -5 } }
				else ui.row { class = "unread-dot", width = 8, height = 8, float = { top = 2, right = 2 } },
		}
	end,
}
