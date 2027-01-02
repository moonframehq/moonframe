-- Tells its parent once that it is drawn, and draws nothing. A view can't
-- send, so `agent-chat` draws this once the provider knows which agent a new
-- chat starts, for a prompt sent before that to go out.

type Props = {}

return component {
	title = "Chat Decided",
	category = "Data",
	icon = "send",
	description = "Sends its parent `decided` as it is first drawn, so a prompt that waited for the agent to be known goes out; draws nothing.",
	when = "`agent-chat` draws it once `app.chat.deciding` is over; use it in a composer of your own that holds prompts back so.",
	example = {},

	init = function(previous: any, _: Props)
		return previous or {}, { { to = "parent", msg = "decided" } }
	end,

	update = function(state)
		return state
	end,

	build = function()
		return ui.row { height = 0, shrink = false }
	end,
}
