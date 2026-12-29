return style {
	font_size = 14,
	radius = 8,

	colors = {
		background = { light = "#ffffff", dark = "#0f0f10" },
		card = { light = "#ffffff", dark = "#1b1b1e" },
		secondary = { light = "#ededee", dark = "#29292c" },
		border = { light = "#e6e6e8", dark = "#2b2b2f" },
		["muted-foreground"] = { light = "#75757a", dark = "#98989f" },
		-- White on the blue of buttons, in dark mode too.
		["accent-foreground"] = "#ffffff",
		["list-hover"] = { light = "#0000000a", dark = "#ffffff12" },
	},

	rules = {
		-- A chat's window, sliding in as the app's window grows for it.
		-- One wider than its pane is cut there, not drawn on over the chat.
		[".window-pane"] = { transition = "slide-fade 320ms cubic-bezier(0.2, 0, 0, 1)", clip = true },
		-- And one of its views, beside another.
		[".window-part"] = { clip = true },
		-- The bar over the window: `border` once there is something beside the chat.
		[".simple-bar"] = { padding = { 0, 10, 0, 14 } },
		[".simple-bar:joined"] = { border = "bottom", border_color = "border" },
		[".open-chats"] = { clip = true },
		[".pane-bar"] = { padding = { 0, 6, 0, 14 }, border = "bottom", border_color = "border" },
		[".bar-pop"] = { transition = "pop 340ms cubic-bezier(0.3, 1.5, 0.6, 1)" },
		[".simple-refused"] = { padding = { 6, 16 } },
		-- With an app in the activity bar: the top bar, the bar and the status
		-- line are one frame around the rest.
		[".simple-frame"] = { background = "secondary" },
		[".simple-card"] = { background = "background", border = "all", border_color = "border", radius = 10 },
		-- The chats and the apps of the activity bar switch with no slide.
		[".activity-pane"] = { transition = "none" },
		-- What packages add: a sidebar, a panel, a status line.
		[".simple-sidebar"] = { background = "secondary/50" },
		-- A navigation that is not the icons, on the frame.
		[".simple-navigation"] = { padding = { 0, 0, 8, 0 } },
		-- It slides as the window's panes do.
		[".simple-panel"] = { background = "secondary/50", transition = "slide-fade 320ms cubic-bezier(0.2, 0, 0, 1)" },
		[".simple-status"] = { padding = { 0, 6 }, border = "top", border_color = "border", size = "small", color = "muted-foreground" },
		[".past-row"] = { padding = { 8, 10 }, radius = 8, gap = 8 },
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
