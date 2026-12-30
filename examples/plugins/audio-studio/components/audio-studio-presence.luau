-- Mods have no leave hook. Keep this mounted even while a device is opening
-- so a switch away always queues Stop behind an outstanding Record.
return component {
	title = "Audio Studio presence",
	category = "Audio Studio",
	icon = "mic-off",
	description = "Stops Audio Studio's native transport when the activity leaves the screen.",
	example = {},
	guarded = "alone",

	init = function()
		return {}, { { to = "parent", msg = "studio-shown" } }
	end,

	update = function() end,

	leave = function()
		return { { to = "provider:audio", msg = "stop" } }
	end,

	build = function()
		return ui.row { float = { top = 0, left = 0 }, width = 0, height = 0 }
	end,
}
