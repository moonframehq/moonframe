-- Sea glass surfaces over the deep blue of the desktop studies.
return style {
	font_size = 14,
	radius = 8,
	colors = {
		background = { light = "#fffefa", dark = "#142e39" },
		foreground = { light = "#122e39", dark = "#f4f4ea" },
		sidebar = { light = "#edf3f1", dark = "#0d2430" },
		muted = { light = "#edf3f1", dark = "#1f4049" },
		secondary = { light = "#dae9e6", dark = "#25505a" },
		border = { light = "#cadad7", dark = "#34545f" },
		["muted-foreground"] = { light = "#506b70", dark = "#aec7c9" },
		accent = { light = "#006d70", dark = "#78dfce" },
		["accent-foreground"] = { light = "#ffffff", dark = "#072e37" },
		warning = { light = "#9b3e12", dark = "#ffc975" },
	},
	rules = {
		[".recording:hover"] = { background = "accent/10" },
		[".result:hover"] = { background = "accent/10" },
	},
}
