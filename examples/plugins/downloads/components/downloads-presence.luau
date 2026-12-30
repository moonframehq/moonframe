-- The shell can unmount a kept activity while a request is in flight.
return component {
	title = "Downloads presence",
	category = "Downloads",
	icon = "download",
	description = "Releases the private connection when Downloads leaves the screen.",
	guarded = "alone",
	example = {},

	init = function()
		return {}, { { to = "parent", msg = "downloads-shown" } }
	end,

	update = function() end,

	leave = function()
		return { { to = "provider:torrent", msg = "disconnect" } }
	end,

	build = function()
		return ui.row { float = { top = 0, left = 0 }, width = 0, height = 0 }
	end,
}
