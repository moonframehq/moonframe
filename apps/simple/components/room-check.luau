-- Answers `"open"`, sent as a chat is opened, with `{ tight = true }` to the
-- shell where there is no room for the chat's window. The shell's `update`
-- can't see the app's window, and a chat is opened by a click, by a package's
-- sidebar and by an agent alike. It draws nothing.

type Props = { id: string?, tight: boolean }

return component {
	title = "Room Check",
	category = "Simple",
	icon = "maximize",
	description = "Tells the shell when a chat is opened with no room for its window.",
	when = "Simple's shell only.",
	props = {
		["tight"] = "whether there is no room beside the chat",
	},
	example = { id = "example", tight = false },

	init = function()
		return {}
	end,

	update = function(state, msg, props: Props)
		if msg == "open" and props.tight then
			return state, { { to = "parent", msg = { tight = true } } }
		end
		return state
	end,

	build = function()
		return ui.row {}
	end,
}
