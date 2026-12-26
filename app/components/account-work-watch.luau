-- Tells `account-work` that it was drawn with another request, once for each:
-- its `id` is made of what is asked for. It draws nothing.

return component {
	title = "Account Work Watch",
	category = "Accounts",
	icon = "eye",
	description = "Tells an `account-work` that what it is asked for changed; it draws nothing.",
	when = "Inside `account-work` only.",
	props = { ["id"] = "made of what is asked for" },
	example = { id = "example" },

	init = function()
		return {}, { { to = "parent", msg = { again = true } } }
	end,

	-- Only a component with an `update` is mounted, and so has its `init` run.
	update = function(state: any)
		return state
	end,

	build = function()
		return ui.row {}
	end,
}
