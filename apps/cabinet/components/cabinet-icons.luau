-- Cabinet Icon view: large gradient-filled blue folders, framed image
-- thumbnails, crisp paper document icons, macOS blue label pill on selection,
-- and an Icon Size slider.

local folder = use "cabinet-folder"
local file_icon = use "file-icon"
local slider = use "slider"
local ctx_menu = use "cabinet-context-menu"

local IMAGE_EXTS = { png = true, jpg = true, jpeg = true, gif = true, webp = true }

local function is_image(entry: any): boolean
	return not entry.dir and entry.extension ~= nil and IMAGE_EXTS[entry.extension] == true
end

local function doc_tile(entry: any, h: number)
	local doc_w = math.floor(h * 0.78)
	return ui.column {
		width = doc_w,
		height = h,
		justify = "center",
		align = "center",
		surface = "muted",
		border = "all",
		style = {
			radius = 5,
			shadow = { color = "#000000/14", y = 2, blur = 6 },
		},
		file_icon { name = entry.name, dir = false },
	}
end

return component {
	title = "Cabinet Icon Grid",
	category = "Data",
	icon = "layout-grid",
	description = "macOS Finder-style icon grid with blue folders, image thumbnails, and an icon-size slider.",
	when = "Cabinet's Icons view.",
	props = {
		entries = "list of directory entries",
		selected = "selected entry path",
		tile_size = "number (96..180) controlling tile width",
		pane_width = "available browser pane width in pixels",
		thumbnails = "path -> ready absolute thumbnail cache path (optional)",
		covers = "folder path -> array of ready cover cache paths (optional)",
		selection = "path -> directory flag multi-selection map (optional)",
		scrub = "{ path, frac } folder cover scrub under the pointer (optional)",
		empty = "message when folder has no items",
	},
	example = {
		entries = {
			{ path = "/Annual financial statements", name = "Annual financial statements", dir = true },
			{ path = "/Quarterly budget estimates.xlsx", name = "Quarterly budget estimates.xlsx", dir = false },
			{ path = "/Notes.txt", name = "Notes.txt", dir = false },
		},
		selected = "/Quarterly budget estimates.xlsx",
		tile_size = 128,
		pane_width = 960,
	},
	build = function(props: any)
		local entries = props.entries or {}
		local selected = props.selected
		local selection = props.selection
		local thumbnails = props.thumbnails
		local covers = props.covers
		local scrub = props.scrub
		local tile_w = math.floor(math.max(96, math.min(180, props.tile_size or 128)))
		local icon_w = math.floor(tile_w * 0.62)
		local icon_h = math.floor(icon_w * 0.78)
		local avail_w = math.max(tile_w + 32, (props.pane_width or 920) - 48)
		local cols = math.max(1, math.floor(avail_w / (tile_w + 16)))

		if #entries == 0 then
			return ui.column {
				grow = true,
				justify = "center",
				align = "center",
				padding = "large",
				gap = "small",
				ui.icon { "folder-open", size = "large", tone = "muted" },
				ui.text { props.empty or "Empty folder", tone = "muted" },
			}
		end

		local function grid_row(row: number)
			local i = (row - 1) * cols + 1
			local row_items: { Child } = {}
			for c = 0, cols - 1 do
				local entry = entries[i + c]
				if not entry then
					break
				end
				local is_sel = selected == entry.path or (selection ~= nil and selection[entry.path] ~= nil)
				local visual: Child
				if entry.dir then
					local cover = if covers then covers[entry.path] else nil
					local frac = if scrub and scrub.path == entry.path then scrub.frac else nil
					visual = folder { width = icon_w, covers = cover, frac = frac }
					if cover and #cover > 1 then
						-- Only folders with several covers listen, and only while hovered.
						visual = ui.column {
							pointer = { scrub = entry.path },
							hover = true,
							visual,
						}
					end
				elseif is_image(entry) and (thumbnails == nil or thumbnails[entry.path] ~= nil) then
					-- A ready cache thumbnail; the original only when no cache is wired.
					local src = if thumbnails then thumbnails[entry.path] else entry.path
					visual = ui.column {
						width = icon_w,
						height = icon_h,
						border = "all",
						style = {
							radius = 5,
							shadow = { color = "#000000/18", y = 2, blur = 6 },
						},
						ui.image { src = tostring(src), fit = "cover", width = icon_w, height = icon_h },
					}
				else
					visual = doc_tile(entry, icon_h)
				end

				local icon_box = ui.column {
					width = icon_w + 14,
					height = icon_h + 12,
					justify = "center",
					align = "center",
					style = {
						radius = 8,
						background = is_sel and "secondary" or nil,
					},
					visual,
				}

				local label_weight: Weight? = if is_sel then "medium" else nil
				local label_tone: Tone? = if not is_sel and entry.hidden then "muted" else nil
				local label_style: Style? = if is_sel then { color = "#ffffff" } else nil
				local accept_drop: Data = if entry.dir then { drop_into = entry.path } else nil

				local label_pill = ui.row {
					self_align = "stretch",
					justify = "center",
					ui.row {
						shrink = true,
						style = {
							padding = { 2, 7 },
							radius = 5,
							background = is_sel and "accent" or nil,
						},
						ui.text {
							entry.name,
							size = "normal",
							weight = label_weight,
							tone = label_tone,
							truncate = true,
							tooltip = entry.name,
							style = label_style,
						},
					},
				}

				local tile = ui.column {
					width = tile_w,
					padding = "small",
					gap = "small",
					align = "center",
					held = true,
					msg = { pick = entry.path, index = i + c },
					context = { ctx_open = entry.path, index = i + c },
					carry = { move_path = entry.path, file_drag = true, directory = entry.dir == true or entry.package == true },
					carry_end = { drag_end = true },
					carry_label = entry.name,
					accept = accept_drop,
					drop = accept_drop,
					icon_box,
					label_pill,
				}
				if props.context_path == entry.path then
					tile = ctx_menu {
						open = true,
						entry = entry,
						count = props.selection_count or 1,
						tile,
					}
				end
				table.insert(row_items, tile)
			end
			return ui.row { gap = "normal", align = "start", table.unpack(row_items) }
		end

		return ui.column {
			grow = true,
			gap = "none",
			ui.column {
				grow = true,
				padding = "large",
				-- A pinch over the grid zooms the tiles; scrolls send nothing.
				wheel = { zoom_tiles = true, pinch_only = true },
				ui.list {
					id = "cabinet-icons",
					grow = true,
					count = math.ceil(#entries / cols),
					row_height = icon_h + 76,
					-- Told only when the visible rows change: the browser derives
					-- the visible entries from first/last and cols.
					range = { viewport = "icons", cols = cols, tile = icon_w },
					row = grid_row,
					scroll_to = props.scroll or if props.reveal then math.ceil(props.reveal / cols) else nil,
				},
			},
			ui.divider(),
			ui.row {
				padding = "none",
				align = "center",
				justify = "end",
				style = { padding = { 4, 14 } },
				slider {
					label = "Icon Size",
					inline = true,
					min = 96,
					max = 180,
					step = 8,
					value = tile_w,
					label_width = 64,
					width = 180,
					change = { tile_size = 0 },
				},
			},
		}
	end,
}
