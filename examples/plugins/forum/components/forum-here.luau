-- Tells the `forum` mod, which keeps the posts, that the page is on screen, to
-- be sent them. A mod isn't told as it goes, and what it draws is.

return component {
	title = "Forum Here",
	category = "Forum",
	icon = "eye",
	description = "Says whether the Forum is on screen; it draws nothing.",
	when = "Inside the Forum plugin only.",
	props = {},
	example = {},

	init = function(_: any, _props: any)
		return {} :: any, { { to = "forum", msg = { here = true } } }
	end,

	-- With one, it has a life of its own, and `leave` is called.
	update = function(state: any)
		return state
	end,

	leave = function(_: any, _props: any): { any }
		return { { to = "forum", msg = { here = false } } }
	end,

	build = function(_props: any): any
		return ui.row { width = 0, height = 0 }
	end,
}
