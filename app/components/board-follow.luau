-- Tells what draws it which board it is to show, once for each: a view can't
-- send, so `diagram-board` draws one named after its `board`, and another
-- speaks up by itself when its window names another board.

type Props = { id: string, board: string }

return component {
	title = "Board Follow",
	category = "Data",
	icon = "workflow",
	description = "Asks for a shared board as it is first drawn, for the `diagram-board` around it; draws nothing.",
	when = "`diagram-board` draws one for its `board`; use that.",
	props = {
		["id"] = "names the board: another board, another id",
		["board"] = "the board's id, sent to what draws it as `{ follow = board }`",
	},
	example = { id = "example", board = "order-flow" },
	init = function(_: any, props: Props)
		return {}, { { to = "parent", msg = { follow = props.board } } }
	end,
	update = function(state: any)
		return state
	end,
	build = function()
		return ui.row { height = 0, shrink = false }
	end,
}
