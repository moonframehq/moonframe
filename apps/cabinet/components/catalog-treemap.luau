-- Storage treemap: squarified rectangles sized by allocated bytes, laid out
-- from the nodes the catalog provider ranked (largest first, tiny ones
-- already aggregated into `other`). The layout depends only on the nodes, so
-- a batch that changes sizes moves rectangles but never reorders by hover.

local PALETTE: { [string]: string } = {
	dir = "#3b82f6", image = "#a855f7", video = "#ec4899", audio = "#f59e0b",
	document = "#10b981", archive = "#f97316", code = "#06b6d4", other = "#8e8e93",
}
local EXT: { [string]: string } = {}
local GROUPS: { [string]: string } = {
	image = "png jpg jpeg gif heic webp tiff bmp svg raw dng",
	video = "mov mp4 m4v mkv avi webm",
	audio = "mp3 m4a wav aac flac aiff",
	document = "pdf doc docx txt md rtf pages key numbers xls xlsx ppt pptx csv",
	archive = "zip tar gz tgz bz2 xz 7z rar dmg iso pkg",
	code = "rs py js ts tsx go c h cpp java kt swift rb sh luau lua toml json yaml yml html css sql",
}
for kind, list in GROUPS do
	for ext in string.gmatch(list, "%S+") do
		EXT[ext] = kind
	end
end

local function keyid(path: string): string
	return string.sub((string.gsub(path, "[^%w_%-]", "_")), -60)
end

local function category(node: any): string
	if node.dir then return "dir" end
	local ext = string.match(string.lower(node.name or ""), "%.([^%.]+)$")
	return EXT[ext or ""] or "other"
end

-- Squarified treemap (Bruls et al.). `items` is sorted by value, descending.
local function squarify(items: { any }, W: number, H: number): { any }
	local total = 0
	for _, it in items do total += it.value end
	local out: { any } = {}
	if total <= 0 or #items == 0 then return out end
	local scale = W * H / total
	local x, y, w, h = 0, 0, W, H
	local i, n = 1, #items

	local function worst(sum: number, lo: number, hi: number, side: number): number
		local s2, r2 = side * side, sum * sum
		return math.max(s2 * hi / r2, r2 / (s2 * lo))
	end

	while i <= n do
		local side = math.min(w, h)
		local row: { any } = {}
		local sum, lo, hi = 0, math.huge, 0
		while i <= n do
			local a = items[i].value * scale
			local nlo, nhi = math.min(lo, a), math.max(hi, a)
			if #row == 0 or worst(sum + a, nlo, nhi, side) <= worst(sum, lo, hi, side) then
				table.insert(row, items[i])
				sum += a
				lo, hi = nlo, nhi
				i += 1
			else
				break
			end
		end
		if w >= h then
			local sw = sum / h
			local cy = y
			for _, it in row do
				local ch = it.value * scale / sw
				table.insert(out, { item = it, x = x, y = cy, w = sw, h = ch })
				cy += ch
			end
			x += sw
			w -= sw
		else
			local sh = sum / w
			local cx = x
			for _, it in row do
				local cw = it.value * scale / sh
				table.insert(out, { item = it, x = cx, y = y, w = cw, h = sh })
				cx += cw
			end
			y += sh
			h -= sh
		end
	end
	return out
end

return component {
	title = "Catalog Treemap",
	category = "Data",
	icon = "chart-pie",
	description = "Squarified storage treemap with aggregated tiny nodes; each cell opens or drills down.",
	when = "The catalog's Storage Map view.",
	props = {
		nodes = "storage nodes: { name, path, allocated, allocated_label, dir }",
		other = "aggregate of the tiny rest: { count, allocated, allocated_label } or nil",
		selected = "path of the selected node",
		width = "canvas width in pixels (default 340)",
		height = "canvas height in pixels (default 240)",
	},
	example = {
		nodes = {
			{ name = "Photos", path = "/a/Photos", allocated = 600, allocated_label = "600 B", dir = true },
			{ name = "movie.mov", path = "/a/movie.mov", allocated = 300, allocated_label = "300 B", dir = false },
			{ name = "notes.txt", path = "/a/notes.txt", allocated = 100, allocated_label = "100 B", dir = false },
		},
	},
	build = function(props: any)
		local W, H = props.width or 340, props.height or 240
		local items: { any } = {}
		for _, node in props.nodes or {} do
			if (node.allocated or 0) > 0 then
				table.insert(items, { value = node.allocated, node = node })
			end
		end
		local other = props.other
		if other and (other.allocated or 0) > 0 then
			table.insert(items, {
				value = other.allocated,
				node = { name = tostring(other.count) .. " smaller items", path = "", allocated_label = other.allocated_label, dir = false, rest = true },
			})
		end
		table.sort(items, function(a: any, b: any) return a.value > b.value end)
		local cells: { any } = {}
		for _, r in squarify(items, W, H) do
			local node = r.item.node
			local cat = if node.rest then "other" else category(node)
			local tint = if node.rest then "#8e8e93/30" else PALETTE[cat] .. "/" .. (if node.dir then "70" else "58")
			local selected = node.path ~= "" and node.path == props.selected
			local label = if r.w >= 64 and r.h >= 34 then ui.column {
				padding = "small",
				gap = "none",
				ui.text { node.name, size = "small", weight = "medium", truncate = true },
				ui.text { node.allocated_label, size = "small", tone = "muted", truncate = true },
			} else nil
			table.insert(cells, ui.column {
				key = if node.path ~= "" then keyid(node.path) else "rest",
				area = { left = r.x / W, top = r.y / H, width = r.w / W, height = r.h / H },
				gap = "none",
				border = "all",
				selected = selected,
				msg = if node.path ~= "" then { catalog_pick = node.path } else nil,
				style = { background = tint, radius = 3 },
				label,
			})
		end
		return ui.column {
			width = W,
			height = H,
			gap = "none",
			surface = "muted",
			style = { radius = 6 },
			table.unpack(cells),
		}
	end,
}
