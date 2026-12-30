-- Only the visible rows of a listing are decoded. Grid tiles use images the
-- provider already has cached, requested by viewport and listing revision.
local file_columns = use "file-columns"
local file_icon = use "file-icon"
local file_preview = use "file-preview"

-- The host can reuse a row only if its entire element tree is frozen.
-- Keep a bounded set of rows, never the directory containing them.
local function frozen(row: any): any
	if table.isfrozen(row) then return row end
	table.freeze(row)
	for _, child in row do
		if type(child) == "table" then frozen(child) end
	end
	return row
end

local function icon(entry: any, lit: boolean): Element
	if lit then
		return ui.icon { name = if entry.dir then "folder" else "file" }
	elseif entry.dir then
		return ui.icon { name = "folder", class = "folder-icon" }
	end
	return file_icon { name = entry.name }
end

local function inspector(p: any): Element?
	local file = p.fs.preview
	if not p.tab.inspect or not file or file.path ~= p.tab.file or p.tab.count > 1 then return nil end
	return file_preview {
		file = file,
		image = p.fs.thumbnails and p.fs.thumbnails[file.path],
		actions = {
			ui.button { "Open", icon = if p.tab.directory then "folder" else "external-link", small = true, variant = "outline", msg = "open" },
			ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", copy = file.path },
		},
	}
end

local function columns(p: any): Element
	local t = p.tab
	local panes: { any } = {}
	for index, path in p.folders do
		local dir = p.fs.directories[path]
		local last = index == #p.folders
		table.insert(panes, {
			path = path, entries = dir and dir.entries, depth = index, revision = dir and dir.revision,
			loading = dir == nil or dir.loading == true,
			error = dir and dir.error and "This folder can't be read",
			child = if last then t.file else p.folders[index + 1],
			active = if t.file then last else index == #p.folders - 1,
			selection = if last then t.selected else nil,
		})
	end
	return file_columns {
		columns = panes, width = 210, reveal = t.row, icon = icon, after = inspector(p),
		row = function(row: any, entry: any, index: number, column: any)
			local deps = { p.session, column.revision, index, entry.path, row.state or false }
			return ui.memo(`folder-{column.depth}-{index % 48}`, deps, function()
				return frozen(ui.row(row))
			end)
		end,
		empty = if t.query ~= "" then "No matching items" else "Empty folder",
	}
end

local function pick(entry: any, index: number, t: any): any
	return { pick = entry.path, parent = t.at, index = index, dir = entry.dir == true }
end

local function list(p: any, dir: any): Element
	local t, entries, width = p.tab, dir.entries, p.width
	local function heading(title: string, key: string, size: number?): Element
		return ui.row {
			width = size, grow = not size, align = "center", gap = "small", msg = { sort = key },
			ui.text { title, weight = "medium", size = "small", tone = if key == t.sort then nil else "muted" },
			key == t.sort and ui.icon { name = if t.descending then "chevron-down" else "chevron-up", size = "small" },
		}
	end
	local function cell(value: string?, size: number, lit: boolean): Element
		return ui.row { width = size, ui.text { value or "—", size = "small", truncate = true, tone = if lit then nil else "muted" } }
	end
	return ui.column {
		grow = true, gap = "none",
		ui.row {
			height = 28, shrink = false, border = "bottom", align = "center", gap = "small", style = { padding = { 0, 14 } },
			heading("Name", "name"),
			width >= 480 and heading("Modified", "modified", 145),
			width >= 625 and heading("Kind", "kind", 116),
			width >= 290 and heading("Size", "size", 78),
		},
		ui.list {
			id = "folder-list", count = #entries, grow = true, row_height = 28, scroll_to = t.row,
			row = function(index: number)
				local entry = entries[index]
				local lit = t.selected[entry.path] ~= nil
				local deps = { p.session, dir.revision, index, entry.path, lit, width }
				return ui.memo(`folder-list-{index % 64}`, deps, function()
					return frozen(ui.row {
						class = "folder-line", selected = lit, height = 26, gap = "small", align = "center",
						msg = pick(entry, index, t), held = true, tooltip = entry.name,
						ui.row {
							grow = true, align = "center", gap = "small",
							icon(entry, lit),
							ui.text { entry.name, truncate = true, tone = if entry.hidden and not lit then "muted" else nil },
							entry.dir and ui.icon { name = "chevron-right", size = "small" },
						},
						width >= 480 and cell(entry.modified_label, 145, lit),
						width >= 625 and cell(entry.kind, 116, lit),
						width >= 290 and cell(entry.size_label, 78, lit),
					})
				end)
			end,
		},
	}
end

local function grid(p: any, dir: any): Element
	local t, cols = p.tab, p.cols
	local entries = dir.entries
	return ui.list {
		id = "folder-grid", grow = true, row_height = 106, count = math.ceil(#entries / cols),
		range = { tiles = cols, revision = dir.revision },
		scroll_to = if t.row then math.ceil(t.row / cols) else nil,
		row = function(row: number)
			local first, last = (row - 1) * cols + 1, math.min(row * cols, #entries)
			local deps: { any } = { p.session, dir.revision, t.at, first, last }
			local items: { any } = {}
			for index = first, last do
				local entry = entries[index]
				items[index - first + 1] = entry
				table.insert(deps, t.selected[entry.path] ~= nil)
				table.insert(deps, (p.fs.thumbnails and p.fs.thumbnails[entry.path]) or false)
			end
			return ui.memo(`folder-grid-{row % 32}`, deps, function()
				local tiles: { any } = {}
				for slot, entry in items do
					local index = first + slot - 1
					local image = p.fs.thumbnails and p.fs.thumbnails[entry.path]
					table.insert(tiles, ui.column {
						class = "folder-tile", selected = t.selected[entry.path] ~= nil,
						width = 108, height = 98, align = "center", gap = "small", justify = "center",
						msg = pick(entry, index, t), held = true, tooltip = entry.name,
						ui.column {
							height = 60, align = "center", justify = "center",
							if image then ui.image { src = image, fit = "contain", width = 80, height = 58 }
							elseif entry.dir then ui.icon { name = "folder", class = "folder-icon", size = 46 }
							else ui.column {
								width = 44, height = 54, border = "all", surface = "background", align = "center",
								justify = "center", style = { radius = 5 }, file_icon { name = entry.name },
							},
						},
						ui.row { max_width = 96, ui.text { entry.name, truncate = true, size = "small" } },
					})
				end
				return frozen(ui.row { gap = "none", table.unpack(tiles) })
			end)
		end,
	}
end

return component {
	title = "Folder Contents",
	category = "Simple",
	icon = "folder",
	description = "Virtual rows, grid tiles and column panes for the guarded folder browser.",
	when = "Internal to folder-window. Use folder-window to browse files.",
	props = { tab = "active tab from the browser" },
	example = {},
	styles = {
		[".folder-icon"] = { color = "#3b9cf2" },
		[".folder-tile"] = { margin = 4, radius = 8 },
		[".folder-tile:hover"] = { background = "list-hover" },
		[".folder-tile:selected"] = { background = "accent/15", color = "accent" },
		[".folder-line"] = { margin = { 1, 6 }, padding = { 0, 8 }, radius = 6 },
		[".folder-line:hover"] = { background = "list-hover" },
		[".folder-line:selected"] = { background = "accent", color = "accent-foreground" },
	},
	build = function(p: any)
		local t = p.tab
		if not t then return ui.column {} end
		if t.mode == "columns" then return columns(p) end
		local dir = p.fs.directories[t.at]
		local note = if not dir or dir.loading then "Loading…"
			elseif dir.error then "This folder can't be read"
			elseif not dir.entries or #dir.entries == 0 then if t.query ~= "" then "No matching items" else "Empty folder"
			else nil
		if note then
			return ui.column {
				grow = true, justify = "center", align = "center",
				ui.icon { name = "folder-open", size = "large", tone = "muted" },
				ui.text { note, tone = "muted" },
			}
		end
		local preview = inspector(p)
		if preview and p.width < 220 then
			return ui.column {
				grow = true, gap = "none",
				ui.button { "Back to Files", icon = "chevron-left", variant = "ghost", small = true, msg = "inspect" },
				preview,
			}
		end
		return ui.row {
			grow = true, gap = "none",
			if t.mode == "grid" then grid(p, dir) else list(p, dir),
			preview and ui.column { width = 274, shrink = false, border = "left", preview },
		}
	end,
}
