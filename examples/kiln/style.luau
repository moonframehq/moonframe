-- Kiln's look: two near-black halves, the sandboxes on a warm black and the
-- board on a cool one, thin borders, and colour only for state.
return style {
	font_size = 13,
	radius = 7,

	colors = {
		background = "#11110f",
		foreground = "#ececea",
		card = "#161614",
		sidebar = "#11110f",
		secondary = "#1c1c1a",
		muted = "#1f1f1d",
		border = "#282825",
		["muted-foreground"] = "#92928c",
		accent = "#4d86ee",
		["accent-foreground"] = "#ffffff",
		success = "#3fc07c",
		warning = "#f0b03f",
		danger = "#ef5350",
		["list-hover"] = "#20201d",
		-- The board's own greys.
		board = "#0b0d0e",
		lane = "#0f1213",
		issue = "#15191b",
		rim = "#20262a",
		violet = "#6f74e8",
	},

	rules = {
		[".priority-icon-urgent"] = { background = "#f0703c" },
		[".window"] = { background = "background", color = "foreground" },
		[".board-half"] = { background = "board", border = "left", border_color = "#000000" },
		tooltip = { background = "#232321", border = true, border_color = "border", radius = 6, color = "foreground" },
		popover = {
			background = "#1a1b1b",
			radius = 9,
			border = true,
			border_color = "#2c2e2f",
			padding = 4,
			shadow = "0 12px 32px -8px #000000aa",
			transition = "fade fast",
		},
		-- A quiet bordered control: the toolbar's, the board's.
		[".control"] = {
			border = "all",
			border_color = "border",
			radius = 7,
			padding = { 0, 11 },
			gap = 7,
			background = "card",
		},
		[".control:hover"] = { background = "list-hover" },
		[".control:selected"] = { background = "#2a2c2d", border_color = "#3a3d3f" },
		[".control:off"] = { opacity = 0.4 },
	},
}
