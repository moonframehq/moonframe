-- Shown when the app picked in the activity bar is there no more, as when
-- another window took it off: the shell goes back to the chats, so what the
-- user reads there counts as read. It draws nothing.

type Props = { id: string? }

return component {
	title = "App Gone",
	category = "Simple",
	icon = "x",
	description = "Tells the shell the app it shows was taken off the activity bar.",
	when = "Simple's shell only.",
	props = {},
	example = { id = "example" },

	-- Each time: the same app may be taken off again.
	init = function(_: any)
		return {}, { { to = "parent", msg = { activity = false } } }
	end,

	update = function(state)
		return state
	end,

	build = function()
		return ui.row {}
	end,
}
