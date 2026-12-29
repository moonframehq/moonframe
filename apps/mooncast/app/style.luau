-- Mooncast's look: one card in a transparent window.
return style {
	font_size = 14,
	radius = 9,

	colors = {
		card = { light = "#fbfbfc", dark = "#1e1e22" },
		border = { light = "#0000001a", dark = "#ffffff1a" },
		["muted-foreground"] = { light = "#6b7078", dark = "#9a9ea8" },
		accent = { light = "#4f46e5", dark = "#8f94ff" },
	},

	rules = {
		[".cast"] = {
			background = "card",
			border = "all",
			border_color = "border",
			radius = 16,
			clip = true,
			shadow = "0 18px 34px -8px #00000059",
		},
		[".cast-bar"] = { padding = { 0, 18 }, gap = 10 },
		[".cast-field"] = { border = "none", background = "card", padding = 0, size = 20 },
		[".cast-list"] = { padding = { 8, 0 } },
		[".cast-row"] = { padding = { 0, 10 }, margin = { 0, 8 }, gap = 12, radius = 9 },
		[".cast-row:hover"] = { background = "foreground/5" },
		[".cast-row:selected"] = { background = "foreground/10" },
		[".cast-tile"] = { radius = 7, background = "foreground/8" },
		[".cast-top"] = { gap = 5, radius = 7, padding = { 3, 5 } },
		[".cast-top:hover"] = { background = "foreground/8" },
		[".cast-dot"] = { background = "success", radius = 9 },
		[".cast-preview"] = { background = "foreground/5", radius = 10, padding = 14 },
		[".cast-foot"] = { padding = { 0, 16 }, gap = 16, border = "top", border_color = "border" },
		[".cast-answer"] = { padding = { 6, 20, 18, 20 }, gap = 12, line_height = 1.5 },
	},
}
