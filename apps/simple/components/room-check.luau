-- Answers `"open"`, sent as a chat is opened, with `{ tight = true }` to the
-- shell where there is no room for the chat's window. The shell's `update`
-- can't see the app's window, and a chat is opened by a click, by a package's
-- sidebar and by an agent alike. For the same reason it asks for the room a
-- chat needs, `{ room = { width, height } }`: the shell doesn't know how wide
-- what shows on its left is. It draws nothing.

type Props = { id: string?, tight: boolean, beside: number }

return component {
	title = "Room Check",
	category = "Simple",
	icon = "maximize",
	description = "Tells the shell when a chat is opened with no room for its window, and asks for the room of a chat beside the navigation.",
	when = "Simple's shell only.",
	props = {
		["tight"] = "whether there is no room beside the chat",
		["beside"] = "how wide the user's navigation is, once the window is no launcher",
	},
	example = { id = "example", tight = false, beside = 48 },

	init = function()
		return {}
	end,

	update = function(state, msg, props: Props)
		if msg == "open" and props.tight then
			return state, { { to = "parent", msg = { tight = true } } }
		elseif type(msg) == "table" and msg.room then
			return state, { { to = "app:grow", msg = { width = msg.room.width + props.beside, height = msg.room.height } } }
		end
		return state
	end,

	build = function()
		return ui.row {}
	end,
}
