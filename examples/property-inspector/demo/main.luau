return mod {
	window = { size = { width = 640, height = 500 } },
	view = function()
		return ui.column {
			padding = "large", gap = "large",
			ui.row {
				align = "center",
				ui.text { "Reading list", size = "title", weight = "semibold" },
				ui.spacer(),
				ui.button { "Pick a control", command = "inspect", variant = "primary" },
			},
			ui.mount "card",
		}
	end,
}
