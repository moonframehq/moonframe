-- Only the parent can subscribe. Release its watch when the activity leaves.
return component {
	title = "Planner presence",
	category = "Planner",
	icon = "calendar-days",
	description = "Follows the private planner while the activity is visible.",
	guarded = "alone",
	example = {},

	init = function()
		return {}, { { to = "parent", msg = "planner-shown" } }
	end,

	update = function() end,

	leave = function()
		return { { to = "provider:planner", msg = { watch = false } } }
	end,

	build = function()
		return ui.row { float = { top = 0, left = 0 }, width = 0, height = 0 }
	end,
}
