-- Only the parent can subscribe. Release its watch when the activity leaves.
return component {
	title = "Documents presence",
	category = "Documents",
	icon = "file-text",
	description = "Follows the private library while the activity is visible.",
	guarded = "alone",
	example = {},

	init = function()
		return {}, { { to = "parent", msg = "documents-shown" } }
	end,

	update = function() end,

	leave = function()
		return { { to = "provider:library", msg = { watch = false } } }
	end,

	build = function()
		return ui.row { float = { top = 0, left = 0 }, width = 0, height = 0 }
	end,
}
