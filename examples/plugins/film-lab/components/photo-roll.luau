-- Page boundaries are also decode boundaries. The provider never hands the
-- view a list of every file in a large folder.
local function button(title: string, msg: any, disabled: boolean?, active: boolean?)
	return ui.button { title, msg = msg, small = true, disabled = disabled, variant = if active then "primary" else "ghost" }
end

local function tile(p: any, item: any)
	local marked = p.marks[tostring(item.index)]
	local selected = item.index == p.library.selected
	local width = if p.strip then 114 else math.max(104, math.floor(((p.width or 900) - 32) / (if p.narrow then 2 else 4)) - 22)
	local height = if p.strip then 62 else math.floor(width * 0.57)
	return ui.column { key = `tile-{item.index}`, width = width + 12, shrink = false, gap = "none",
		style = { padding = 6, radius = 8, background = if selected then "accent/15" else "background" },
		ui.column { msg = { action = "select", index = item.index }, width = width, height = height,
			align = "center", justify = "center", tooltip = item.name,
			if item.thumb then ui.image { src = item.thumb, width = width, height = height, fit = "contain" }
			else ui.text { if item.broken then "Unavailable" else "…", tone = "muted", size = "small" } },
		ui.row { gap = "none", align = "center",
			ui.button { icon = if marked then "check" else "plus", tooltip = if marked then "Unmark" else "Mark for batch",
				small = true, variant = if marked then "primary" else "ghost", msg = { mark = item.index }, disabled = not item.thumb },
			ui.text { item.name, size = "small", truncate = true },
			if item.notes.rating > 0 then ui.text { ` ★{item.notes.rating}`, size = "small" } else nil,
		},
	}
end

local function grid(p: any)
	local lib = p.library
	local pins: { any } = {}
	local rows: { any } = {}
	local row: { any } = {}
	local cols = if p.narrow then 2 else 4
	for i, item in lib.entries do
		if item.gps and lib.location then
			table.insert(pins, { lat = item.gps[1], lon = item.gps[2], label = tostring(i), msg = { action = "select", index = item.index } })
		end
		table.insert(row, tile(p, item))
		if i % cols == 0 or i == #lib.entries then
			table.insert(rows, ui.row { shrink = false, gap = "small", table.unpack(row) })
			row = {}
		end
	end
	return ui.column { grow = true, padding = "normal", scroll = "y",
		ui.row { align = "center", shrink = false,
			ui.input { id = "lab-query", value = p.query or "", placeholder = "File, tag or album", change = { field = "query" }, submit = "search", grow = true },
			button("Search", "search"),
			button(if lib.stars == 0 then "All ratings" else `★ {lib.stars}+`, { stars = (lib.stars + 1) % 6 }),
			button(if lib.location then "Hide places" else "Show places", { action = "location", enabled = not lib.location }, false, lib.location),
		},
		if lib.location and #pins > 0 and p.maps then ui.map { center = { pins[1].lat, pins[1].lon }, pins = pins, zoom = 5, height = 240 }
		elseif lib.location then ui.text { if p.maps then "No located photos loaded on this page." else "Map support is unavailable.", tone = "muted" } else nil,
		if lib.total == 0 then ui.text { "No matching photos.", tone = "muted" } else nil,
		table.unpack(rows),
	}
end

return component {
	title = "Photo roll", category = "Simple", icon = "images",
	description = "One page of a library as a contact sheet or a filmstrip.",
	when = "Supply a library page and the marked photo indices.",
	props = { library = "page of thumbnails", strip = "show a single row" }, example = {},
	build = function(p: any)
		local lib = p.library
		if not lib then return ui.column {} end
		local tiles: { any } = {}
		if p.strip then
			for _, item in lib.entries do table.insert(tiles, tile(p, item)) end
		end
		local count = #p.indices
		return ui.column { gap = "none", grow = not p.strip, shrink = false, border = "top",
			ui.row { padding = "small", align = "center", gap = "small", shrink = false, scroll = "x", scrollbar = false,
				button("‹", { action = "page", page = lib.page - 1 }, lib.page <= 1),
				ui.text { `{lib.page} / {math.max(1, lib.pages)}    ·    {lib.total} photos`, size = "small", tone = "muted" },
				button("›", { action = "page", page = lib.page + 1 }, lib.page >= lib.pages),
				button(if count > 0 then `Clear ({count})` else "Mark page", "marks"),
				if count > 0 and p.strip then button("Apply as variants", "apply") else nil,
				if count > 0 then button("Export marked", "batch", p.exporting, true) else nil,
				if not p.strip then button("Back up catalogue", "backup") else nil,
			},
			if p.strip then ui.row { scroll = "x", gap = "small", height = 108, scrollbar = false,
				scroll_to = if lib.selected then `tile-{lib.selected}` else nil, table.unpack(tiles) } else grid(p),
		}
	end,
}
