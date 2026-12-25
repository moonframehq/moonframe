-- Asks once, as it first shows, for the app's window to be at least so large.
-- It draws nothing.

type Props = { id: string?, width: number, height: number }

return component {
	title = "Make Room",
	category = "Simple",
	icon = "maximize",
	description = "Grows the app's window once, as something that needs the room first shows.",
	when = "Simple's shell only.",
	props = {
		["width"] = "how wide the app's window grows, at least",
		["height"] = "how high it grows, at least",
	},
	example = { id = "example", width = 1000, height = 480 },

	init = function(previous: any, props: Props)
		-- Once: the app's window reopens as large as it was. The shell gives
		-- another `id` to ask again.
		if previous then
			return previous
		end
		return { asked = true }, { { to = "app:grow", msg = { width = props.width, height = props.height } } }
	end,

	update = function(state)
		return state
	end,

	build = function()
		return ui.row {}
	end,
}
