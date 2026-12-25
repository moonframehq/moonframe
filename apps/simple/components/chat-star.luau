-- The star that keeps a chat at hand.

local icon_button = use "icon-button"

type Props = { chat: string, on: boolean? }

return component {
	title = "Chat Star",
	category = "Simple",
	icon = "star",
	description = "Marks a chat as a favorite, or no longer one.",
	when = "Simple's shell only: it hears `{ favorite = id, on }`.",
	props = {
		["chat"] = "the chat's id",
		["on"] = "it is a favorite",
	},
	example = { chat = "a", on = true },

	build = function(props: Props)
		local on = props.on == true
		return icon_button {
			icon = if on then "star-fill" else "star",
			size = "small",
			tooltip = if on then "Remove from favorites" else "Add to favorites",
			tone = if on then "accent" else nil,
			msg = { favorite = props.chat, on = not on },
		}
	end,
}
