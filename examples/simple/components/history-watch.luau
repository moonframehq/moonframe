-- Sends its parent `msg` each time it is first drawn. A view can't send, so
-- one that sees in `app` that something changed draws this with another `id`:
-- a component no longer drawn starts over when it is drawn again. Unlike
-- `simple-once`, it asks again after a relaunch, and its ids may repeat.
-- It draws nothing.

type Props = { id: string?, msg: any }

return component {
	title = "History Watch",
	category = "Simple",
	icon = "send",
	description = "Sends its parent a message each time it is first drawn; draws nothing.",
	when = "Simple's own components, to ask again for what the chat provider says is out of date.",
	props = {
		["msg"] = "what it sends its parent",
	},
	example = { id = "example", msg = "example" },

	init = function(_: any, props: Props)
		return {}, { { to = "parent", msg = props.msg } }
	end,

	update = function(state)
		return state
	end,

	build = function()
		return ui.row { width = 0, shrink = false }
	end,
}
