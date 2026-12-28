-- Tells the `linear` mod, which agents ask, that the Linear app is on screen:
-- only that one has issues to answer with. A mod isn't told as it goes, and
-- what it draws is.

return component {
	title = "Linear Here",
	category = "Linear",
	icon = "eye",
	description = "Says whether the Linear app is on screen; it draws nothing.",
	when = "Inside the Linear plugin only.",
	props = {},
	example = {},

	init = function(_: any, _props: any)
		return {} :: any, { { to = "linear", msg = { here = true } } }
	end,

	-- With one, it has a life of its own, and `leave` is called.
	update = function(state: any)
		return state
	end,

	leave = function(_: any, _props: any): { any }
		return { { to = "linear", msg = { here = false } } }
	end,

	build = function(_props: any): any
		return ui.row { width = 0, height = 0 }
	end,
}
