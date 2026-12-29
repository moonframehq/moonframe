-- Native Storage Map treemap: renders squarified rectangles precomputed by
-- `disktree_core::treemap::layout` (via `provider:diskmap`). Supports flat and
-- nested directory frames with parent title bands, `disktree_core::classify`
-- category colors, and reclaimable highlights.

local PALETTE: { [string]: string } = {
	code = "#06b6d4",
	agent_scratch = "#f59e0b",
	toolchain = "#6366f1",
	synced = "#0ea5e9",
	git = "#f97316",
	media = "#a855f7",
	documents = "#10b981",
	cache = "#eab308",
	other = "#3b82f6",
}

local function keyid(tile: any, index: number): string
	local raw = if tile.path and tile.path ~= "" then tile.path else ("other_" .. tostring(index))
	return tostring(tile.depth or 0) .. "_" .. string.sub((string.gsub(raw, "[^%w_%-]", "_")), -52)
end

local function tile_size_label(tile: any, metric: string): string
	if metric == "apparent" then
		return tile.apparent_label or ""
	elseif metric == "files" then
		local n = tile.files or 0
		return tostring(n) .. (if n == 1 then " file" else " files")
	end
	return tile.allocated_label or ""
end

return component {
	title = "Diskmap Treemap",
	category = "Data",
	icon = "chart-pie",
	description = "Nested squarified treemap driven by disktree-core layout, category classification and reclaimable flags.",
	when = "Cabinet's native Storage Map pane.",
	props = {
		tiles = "precomputed treemap tiles from provider:diskmap",
		metric = "active metric: allocated | apparent | files",
		selected = "path of the selected node",
		width = "canvas width in pixels (default 340)",
		height = "canvas height in pixels (default 240)",
	},
	example = {
		metric = "allocated",
		tiles = {
			{
				name = "Artwork", path = "/a/Artwork", dir = true, others = false, depth = 0,
				left = 0, top = 0, width = 0.6, height = 1, px_w = 204, px_h = 240,
				allocated = 733200, apparent = 720000, files = 8,
				allocated_label = "716 KiB", apparent_label = "703 KiB",
				category = "media", reclaimable = false,
			},
			{
				name = "target", path = "/a/target", dir = true, others = false, depth = 0,
				left = 0.61, top = 0, width = 0.39, height = 1, px_w = 132, px_h = 240,
				allocated = 480000, apparent = 480000, files = 12,
				allocated_label = "469 KiB", apparent_label = "469 KiB",
				category = "cache", reclaimable = true, reclaim_reason = "build output",
			},
		},
	},
	build = function(props: any)
		local W, H = props.width or 340, props.height or 240
		local metric = props.metric or "allocated"
		local cells: { any } = {}

		for idx, tile in props.tiles or {} do
			local has_header = tile.header ~= nil
			local base = if tile.others then "#8e8e93"
				elseif tile.reclaimable then "#f59e0b"
				else (PALETTE[tile.category or "other"] or "#3b82f6")
			local alpha = if tile.others then "28"
				elseif has_header then "26"
				elseif (tile.depth or 0) > 0 then "68"
				elseif tile.dir then "56"
				else "72"
			local tint = base .. "/" .. alpha
			local is_selected = tile.path ~= nil and tile.path ~= "" and tile.path == props.selected
			local px_w = tile.px_w or ((tile.width or 0) * W)
			local px_h = tile.px_h or ((tile.height or 0) * H)
			local size_text = tile_size_label(tile, metric)

			local label: any = nil
			if has_header then
				if px_w >= 46 then
					local caption = if px_w >= 110 and size_text ~= "" then tile.name .. " · " .. size_text else tile.name
					label = ui.row {
						gap = "none",
						align = "center",
						style = { padding = { 1, 5 } },
						ui.text { caption, size = "small", weight = "medium", truncate = true },
					}
				end
			elseif px_w >= 58 and px_h >= 34 then
				local meta = if tile.reclaimable and px_h >= 50 then size_text .. " · " .. (tile.reclaim_reason or "reclaimable") else size_text
				label = ui.column {
					padding = "small",
					gap = "none",
					ui.text { tile.name, size = "small", weight = "medium", truncate = true },
					meta ~= "" and ui.text { meta, size = "small", truncate = true, style = { opacity = 0.75 } } or nil,
				}
			end

			table.insert(cells, ui.column {
				key = keyid(tile, idx),
				area = {
					left = tile.left or 0,
					top = tile.top or 0,
					width = tile.width or 0,
					height = tile.height or 0,
				},
				gap = "none",
				border = "all",
				selected = is_selected,
				msg = if tile.path ~= nil and tile.path ~= "" then { diskmap_pick = tile.path } else nil,
				style = {
					background = tint,
					radius = if has_header then 4 else 3,
					border_color = if is_selected then "foreground" else nil,
				},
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
