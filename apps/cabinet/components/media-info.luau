-- Cabinet rich preview body for non-movie kinds: PDF first page, image
-- facts, archive listing, font names, Markdown or code text.

local key_values = use "key-values"

return component {
	title = "Media Info",
	category = "Media",
	icon = "info",
	description = "Facts and bounded content for a selected PDF, image, archive, font, Markdown or code file.",
	when = "Beneath the stage in Cabinet's media pane.",
	props = {
		image = "cached preview image path",
		reading = "state object published by the media provider",
	},
	example = { reading = { kind = "code", rows = { { "Size", "1 KB" } }, text = "print('hi')", lang = "py" } },
	build = function(props: any)
		local r = props.reading or {}
		local parts: { any } = {}
		if r.error then
			table.insert(parts, ui.text { r.error, size = "small", tone = "danger" })
		end
		if r.kind == "pdf" and r.page_image then
			table.insert(parts, ui.column {
				height = 260,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				ui.image { src = tostring(r.page_image), fit = "contain", height = 250 },
			})
		elseif r.kind == "image" and props.image then
			table.insert(parts, ui.column {
				height = 220,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				ui.image { src = props.image, fit = "contain", height = 212 },
			})
		end
		if r.kind == "markdown" and r.text then
			table.insert(parts, ui.column { height = 320, scroll = "y", padding = "small", surface = "muted", style = { radius = 8 }, ui.markdown { text = r.text } })
		elseif r.kind == "code" and r.text then
			table.insert(parts, ui.column {
				height = 320,
				scroll = "both",
				padding = "small",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				ui.text { r.text, size = "small", style = { font = "mono" } },
			})
			if r.truncated then
				table.insert(parts, ui.text { "Showing the first 64 KB", size = "small", tone = "muted" })
			end
		elseif r.kind == "archive" and r.entries then
			local rows: { any } = {}
			for _, e in r.entries do
				table.insert(rows, ui.row {
					gap = "small",
					ui.icon { if e.dir then "folder" else "file", size = "small", tone = "muted" },
					ui.row { grow = true, ui.text { e.name, size = "small", truncate = true } },
				})
			end
			table.insert(parts, ui.column { height = 260, scroll = "y", gap = "none", padding = "small", surface = "muted", style = { radius = 8 }, table.unpack(rows) })
		end
		if r.rows then
			table.insert(parts, key_values { width = 84, rows = r.rows })
		end
		return ui.column { gap = "normal", table.unpack(parts) }
	end,
}
