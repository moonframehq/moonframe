return style {
	font_size = 14,
	radius = 8,

	colors = {
		background = { light = "#ffffff", dark = "#0f0f10" },
		card = { light = "#ffffff", dark = "#1b1b1e" },
		secondary = { light = "#ededee", dark = "#29292c" },
		border = { light = "#e6e6e8", dark = "#2b2b2f" },
		["muted-foreground"] = { light = "#75757a", dark = "#98989f" },
		["list-hover"] = { light = "#0000000a", dark = "#ffffff12" },
	},

	rules = {
		-- A chat's window, sliding in as the app's window grows for it.
		[".window-pane"] = { transition = "slide-fade 320ms cubic-bezier(0.2, 0, 0, 1)" },
		-- The bar over the window: `border` once there is something beside the chat.
		[".simple-bar"] = { padding = { 0, 10, 0, 14 } },
		[".simple-bar:joined"] = { border = "bottom", border_color = "border" },
		-- A package's sidebar.
		[".simple-sidebar"] = { background = "secondary/50" },
		[".past-row"] = { padding = { 0, 10 }, radius = 8 },
		[".past-row:hover"] = { background = "list-hover" },
		[".past-row:selected"] = { background = "secondary" },
		[".past-search"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 8, 12 } },
		[".favorites"] = { padding = { 0, 8, 0, 0 } },
		[".favorite"] = { padding = { 3, 10 }, radius = 999, background = "secondary" },
		[".favorite:hover"] = { background = "muted-foreground/25" },
		[".floating-chat"] = {
			background = "background",
			border = "all",
			border_color = "border",
			radius = 14,
			shadow = "0 8px 30px #00000026",
		},
	},
}
