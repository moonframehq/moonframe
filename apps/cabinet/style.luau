-- Cabinet's light and dark themes, inspired by macOS Finder.
return style {
	font_size = 13,
	radius = 8,

	colors = {
		background = { light = "#ffffff", dark = "#1e1e1e" },
		foreground = { light = "#1d1d1f", dark = "#ececed" },
		sidebar = { light = "#ececef", dark = "#272729" },
		muted = { light = "#f5f5f7", dark = "#262628" },
		secondary = { light = "#e5e5ea", dark = "#333336" },
		border = { light = "#e1e1e6", dark = "#323235" },
		["muted-foreground"] = { light = "#6e6e73", dark = "#98989d" },
		accent = { light = "#007aff", dark = "#389bff" },
		["list-hover"] = { light = "#00000008", dark = "#ffffff0a" },
		["list-active"] = { light = "#007aff", dark = "#0a84ff" },
		-- macOS Finder toolbar capsules (frosted glass pills, light & dark).
		pill = { light = "#f2f2f5", dark = "#2c2c2f" },
		["pill-border"] = { light = "#00000014", dark = "#ffffff18" },
		["pill-active"] = { light = "#ffffff", dark = "#46464a" },
		["pill-hover"] = { light = "#0000000c", dark = "#ffffff14" },
	},

	rules = {
		-- Quick Look and the prompts fade and slide in, and out again; a
		-- reopen mid-close turns back from where it is. Reduce motion makes
		-- every transition a jump.
		overlay = { transition = "slide-fade fast ease-out" },
		["overlay-backdrop"] = { background = "#000000/24", transition = "fade fast ease-out" },
		-- Sidebar rows ease between their idle and active looks.
		[".cab-nav:active"] = { background = "secondary", transition = "fade fast ease-out" },
		[".cab-nav:idle"] = { background = "secondary/0", transition = "fade fast ease-out" },
		-- Finder-style toolbar capsules and icon targets.
		[".cab-pill"] = {
			background = "pill",
			border = "all",
			border_color = "pill-border",
			radius = 999,
			shadow = { color = "#000000/12", blur = 8, y = 1 },
		},
		[".cab-pill-btn"] = { radius = 999, color = "foreground" },
		[".cab-pill-btn:hover"] = { background = "pill-hover" },
		[".cab-pill-btn:selected"] = { background = "pill-active" },
		[".cab-seg"] = { radius = 999, color = "muted-foreground" },
		[".cab-seg:hover"] = { background = "pill-hover", color = "foreground" },
		[".cab-seg-active"] = {
			radius = 999,
			background = "pill-active",
			color = "foreground",
			shadow = { color = "#000000/14", blur = 4, y = 1 },
		},
		-- Miller columns grow in and shrink away as folders open and close.
		[".cab-col"] = { transition = "slide-fade fast ease-out" },
		-- As the list's and the icons' names: white on the blue, dark or light.
		[".file-columns-row:picked"] = { background = "accent", color = "#ffffff" },
		pane = { transition = "slide-fade fast ease-out" },
		["input-caret"] = { background = "accent" },
		["input-selection"] = { background = "accent/24" },
		["input-placeholder"] = { color = "muted-foreground" },
	},
}
