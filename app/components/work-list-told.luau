-- Tells a `work-list-watch` once how the chats of the items are: its `id` is
-- made of what it tells, so each change makes another. It draws nothing.

return component {
	title = "Work List Told",
	category = "Lists",
	icon = "eye",
	description = "Says once how the chats of a `work-list`'s items are; it draws nothing.",
	when = "Inside `work-list-watch` only.",
	props = { ["doing"] = "what to tell" },
	example = { id = "example", doing = {} },

	init = function(_: any, props: any)
		return {}, { { to = "parent", msg = { doing = props.doing } } }
	end,

	update = function(state: any)
		return state
	end,

	build = function()
		return ui.row {}
	end,
}
