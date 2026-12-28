-- What takes the space in a folder, as boxes: each folder in it has a color of
-- its own and stands apart under its name, what is in that in shades of it.
-- `provider:diskmap` lays the boxes out (`groups = true`).
-- `disk_boxes { data = true }` gives `color(row)` and `icon(entry)` instead,
-- for what is drawn beside the map.

type Props = {
	data: boolean?,
	tiles: { any }?,
	selected: string?,
	measure: any,
}

-- By size, so the largest are told apart best. White reads on each.
local HUES = { "#7c3aed", "#db2777", "#2563eb", "#0d9488", "#ea580c", "#65a30d", "#ca8a04", "#0891b2" }
local REST = "#64748b"

local ICONS: { [string]: string } = {
	-- keep-sorted start
	[".cache"] = "refresh-cw",
	[".trash"] = "trash-2",
	["applications"] = "layout-grid",
	["backups"] = "archive",
	["code"] = "code",
	["desktop"] = "monitor",
	["dev"] = "code",
	["documents"] = "file-text",
	["downloads"] = "download",
	["library"] = "library",
	["movies"] = "film",
	["music"] = "music",
	["pictures"] = "image",
	["projects"] = "code",
	["src"] = "code",
	["videos"] = "film",
	-- keep-sorted end
}

local function color(row: number?): string
	return if row then HUES[row] or REST else REST
end

local function icon(entry: any): string
	return ICONS[string.lower(entry.name)] or if entry.dir then "folder" else "file"
end

-- `hex`, darker: opaque, so the words on it read as well in a light window.
local function shade(hex: string, by: number): string
	local parts: { string } = {}
	for at = 2, 6, 2 do
		local value = tonumber(string.sub(hex, at, at + 1), 16) or 0
		table.insert(parts, string.format("%02x", math.floor(value * by)))
	end
	return "#" .. table.concat(parts)
end

-- Around a folder picked, under the boxes in it, which keep a gap from its edge.
local function ring(tile: any): Element
	return ui.column {
		area = { left = tile.left, top = tile.top, width = tile.width, height = tile.height },
		class = "disk-box-ring",
	}
end

local function head(tile: any): Element
	local band = tile.header
	return ui.row {
		area = { left = tile.left, top = tile.top, width = tile.width, height = band.height },
		class = "disk-box-head",
		align = "center",
		msg = { diskmap_pick = tile.path },
		ui.icon { name = icon(tile) :: any, size = "small", style = { color = color(tile.group) :: any } },
		ui.text { tile.name, size = "small", weight = "medium", truncate = true },
		tile.px_w > 130 and ui.text { tile.allocated_label, size = "small", tone = "muted" },
	}
end

-- `at` is its place among the boxes of its color.
local function box(tile: any, at: number, selected: boolean): Element
	local hue = if tile.others then REST else color(tile.group)
	local light = math.max(0.66, 1 - (at - 1) * 0.07)
	local wide, high = tile.px_w, tile.px_h
	local label: any = nil
	if wide >= 62 and high >= 46 then
		label = ui.column {
			class = "disk-box-label",
			grow = true,
			justify = "end",
			ui.text { tile.name, size = "small", truncate = true, class = "disk-box-name" },
			tile.allocated_label ~= "" and ui.text {
				tile.allocated_label,
				size = if wide >= 120 and high >= 90 then "title" else "small",
				weight = "bold",
				truncate = true,
			},
		}
	elseif wide >= 52 and high >= 24 then
		label = ui.column {
			class = "disk-box-label",
			grow = true,
			justify = "end",
			ui.text { if tile.others then tile.name else tile.allocated_label, size = "small", weight = "bold", truncate = true },
		}
	end
	return ui.column {
		area = { left = tile.left, top = tile.top, width = tile.width, height = tile.height },
		class = "disk-box",
		gap = "none",
		msg = if tile.path ~= "" then { diskmap_pick = tile.path } else nil,
		tooltip = if tile.allocated_label ~= "" then `{tile.name}, {tile.allocated_label}` else tile.name,
		style = {
			gradient = { from = shade(hue, light) :: any, to = shade(hue, light * 0.72) :: any, angle = 160 },
			border_color = if selected then "foreground" else nil,
		},
		label,
		tile.reclaimable and wide >= 70 and high >= 46 and ui.row {
			float = { top = 7, right = 7 },
			ui.icon { name = "sparkles", size = "small", style = { color = "#ffffff" } },
		},
	}
end

return component {
	title = "Disk Boxes",
	category = "Simple",
	icon = "layout-grid",
	description = "What takes the space in a folder, as boxes in the colors of the folders they are in; fills its space.",
	when = "Inside `mods/disk-map` only. In a window use `disk-window`.",
	props = {
		["tiles"] = "`tiles` of `provider:diskmap`, asked for with `groups = true`",
		["selected"] = "path of the box picked; a click sends `{ diskmap_pick = path }`",
		["measure"] = "message sent with its `width` and `height` as they change, for the provider's `viewport`",
		["data"] = "gives `color(row)` and `icon(entry)` in place of the boxes",
	},
	styles = {
		[".disk-box"] = { radius = 8, border = "all", border_color = "#00000000", color = "#ffffff" },
		[".disk-box:hover"] = { border_color = "#ffffff80" },
		[".disk-box-ring"] = { radius = 10, border = "all", border_color = "foreground" },
		[".disk-box-head"] = { padding = { 0, 2 }, gap = 6 },
		[".disk-box-label"] = { padding = { 6, 9 }, gap = 0 },
		[".disk-box-name"] = { opacity = 0.9 },
	},
	example = {
		tiles = {
			{ name = "Movies", path = "/a/Movies", dir = true, group = 1, left = 0, top = 0, width = 1, height = 1, px_w = 400, px_h = 240, header = { height = 0.1 }, allocated_label = "286 GiB" },
			{ name = "Footage", path = "/a/Movies/Footage", dir = true, group = 1, left = 0, top = 0.1, width = 0.6, height = 0.9, px_w = 240, px_h = 216, allocated_label = "212 GiB" },
			{ name = "Exports", path = "/a/Movies/Exports", dir = true, group = 1, left = 0.61, top = 0.1, width = 0.39, height = 0.9, px_w = 156, px_h = 216, allocated_label = "74 GiB" },
		} :: { any },
	},

	build = function(props: Props): any
		if props.data then
			return { color = color, icon = icon }
		end
		local cells: { any } = {}
		local counts: { [number]: number } = {}
		for _, tile in props.tiles or {} do
			local selected = tile.path ~= "" and tile.path == props.selected
			if tile.header then
				if selected then
					table.insert(cells, ring(tile))
				end
				table.insert(cells, head(tile))
				continue
			end
			local group = tile.group or 0
			counts[group] = (counts[group] or 0) + 1
			table.insert(cells, box(tile, counts[group], selected))
		end
		return ui.column {
			grow = true,
			scroll = if props.measure ~= nil then true else nil,
			scrollbar = false,
			measure = props.measure,
			gap = "none",
			table.unpack(cells),
		}
	end,
}
