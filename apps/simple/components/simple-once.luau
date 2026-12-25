-- Sends its parent `msg` once, as it is first drawn. A view can't send, so a
-- parent that sees in `app` that it should act draws one, with an id of its
-- own for that moment, and its `init` tells the parent.

type Props = { msg: any }

return component {
	title = "Simple Once",
	category = "Simple",
	icon = "send",
	description = "Sends its parent a message once, as it is first drawn; draws nothing.",
	when = "Simple's own components, to act on what their view sees in `app`.",
	props = {
		["msg"] = "what it sends its parent",
	},
	example = { msg = "example" },

	init = function(previous: any, props: Props)
		if previous then
			return previous
		end
		return { sent = true }, { { to = "parent", msg = props.msg } }
	end,

	update = function(state)
		return state
	end,

	build = function()
		return ui.row { width = 0, shrink = false }
	end,
}
