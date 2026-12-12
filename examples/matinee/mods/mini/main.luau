-- An always-on-top window reading the same ring. The main player takes
-- its own surface off screen while this one is open.
return mod {
	title = "Matinee",
	window = { size = { width = 480, height = 310 }, min_size = { width = 300, height = 210 } },
	view = function(_, app)
		local engine: any = (app :: any).engine or {}
		local video: any = (engine.media or {}).video or {}
		return ui.column {
			gap = "none",
			grow = true,
			ui.row {
				drag = true,
				height = 40,
				align = "center",
				style = { padding = { 0, 8, 0, 84 } },
				ui.button { icon = if engine.state == "playing" then "pause" else "play", variant = "ghost", to = "player", msg = "toggle" },
				ui.text { if engine.countdown then `Next in {engine.countdown}s` else "Matinee", size = "small" },
				ui.spacer(),
				engine.countdown and ui.button { "Cancel", variant = "ghost", to = "player", msg = "cancel-next" },
				ui.button { icon = "picture-in-picture-2", tooltip = "Return to player", variant = "ghost", to = "player", msg = "mini" },
			},
			ui.video { source = "matinee", color = video.color or "rec709", extended = video.hdr or false, filter = "linear" },
		}
	end,
}
