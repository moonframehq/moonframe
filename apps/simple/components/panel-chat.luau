-- Tells its parent which chat an app's panel shows, while it does: what
-- packages draw over the message box (region `chat`) is about that one, not
-- the chat behind the app. A view can't send, so this is drawn with an id of
-- its own for each chat, and says so as it comes and as it goes.

type Props = { id: string?, chat: string }

return component {
	title = "Panel Chat",
	category = "Simple",
	icon = "message-circle",
	description = "Tells its parent the chat an app's panel shows, as it is drawn and as it goes; draws nothing.",
	when = "`app-chat` draws it in its panel.",
	props = {
		["id"] = "one for each chat",
		["chat"] = "the chat shown. Sent as { panel_chat = chat, shown = boolean }",
	},
	example = { id = "example", chat = "a" },

	init = function(_: any, props: Props)
		return {}, { { to = "parent", msg = { panel_chat = props.chat, shown = true } } }
	end,

	update = function(state)
		return state
	end,

	leave = function(_: any, props: Props)
		return { { to = "parent", msg = { panel_chat = props.chat, shown = false } } }
	end,

	build = function()
		return ui.row { width = 0, height = 0, shrink = false }
	end,
}
