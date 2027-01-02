-- What the other computer's chat shows. The figures are made up.
local FOLDERS = {
	{ name = "Footage", size = 412, color = "#7c6cf0" },
	{ name = "Photos", size = 188, color = "#e0709a" },
	{ name = "Backups", size = 121, color = "#e5a13c" },
	{ name = "Projects", size = 64, color = "#3fae8c" },
	{ name = "Music", size = 37, color = "#4b93e0" },
}
local WIDTH, TOTAL = 680, 822

return mod {
	tab = { title = "Studio's disk", icon = "hard-drive", props = { chat = "right", width = 360 } },
	agents = true,
	view = function()
		local strip: { any }, rows: { any } = { height = 36, width = WIDTH, style = { gap = 3 } }, { style = { gap = 16 } }
		for _, folder in FOLDERS do
			table.insert(strip, ui.row { height = 36, width = math.floor((WIDTH - 12) * folder.size / TOTAL),
				style = { background = folder.color, radius = 6 } })
			table.insert(rows, ui.row { align = "center", gap = "normal",
				ui.row { width = 12, height = 12, style = { background = folder.color, radius = 6 } },
				ui.text { folder.name, size = "large" }, ui.spacer(),
				ui.text { `{folder.size} GB`, size = "large", weight = "medium" } })
		end
		return ui.column { grow = true, align = "center", justify = "center",
			ui.column { width = WIDTH, style = { gap = 28 },
				ui.column { gap = "small", ui.text { `{TOTAL} GB used`, size = "headline", weight = "semibold" },
					ui.text { "Studio, home folder", tone = "muted" } },
				ui.row(strip), ui.column(rows) },
		}
	end,
}
