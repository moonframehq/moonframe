-- Mockups for Cabinet, a local file browser inspired by macOS Finder
-- (plans/cabinet.md). Five screens drawn with Moonframe's own components and
-- realistic sample data (no provider yet).

local table_view = use "table"
local sidebar = use "sidebar"
local segmented = use "segmented"
local icon_button = use "icon-button"
local search = use "search-field"
local status_bar = use "status-bar"
local breadcrumbs = use "breadcrumbs"
local file_icon = use "file-icon"
local key_values = use "key-values"
local pill = use "pill"
local slider = use "slider"
local tabs = use "tabs"

-- Lists in a mockup mix optional fields; typed loosely for the checker.
local function loose(list: { any }): { any }
	return list
end

------------------------------------------------------------------------
-- Demo filesystem data

local TAG_COLORS = {
	Red = "#ef4444",
	Orange = "#f97316",
	Yellow = "#eab308",
	Green = "#22c55e",
	Blue = "#3b82f6",
	Purple = "#a855f7",
	Gray = "#6b7280",
}

local FILES = loose {
	{ id = "1", name = "Architecture", dir = true, open = true, modified = "Today, 14:22", size = "—", kind = "Folder", tags = { "Blue" } },
	{ id = "2", name = "Design", dir = true, modified = "Yesterday, 19:05", size = "—", kind = "Folder", tags = { "Purple" } },
	{ id = "3", name = "Releases", dir = true, modified = "Dec 12, 2026", size = "—", kind = "Folder", tags = {} },
	{ id = "4", name = "cabinet-plan.md", dir = false, modified = "Today, 16:48", size = "12 KB", kind = "Markdown Document", tags = { "Blue", "Green" } },
	{ id = "5", name = "hero-light.png", dir = false, modified = "Today, 11:30", size = "2.4 MB", kind = "PNG Image", tags = { "Orange" }, thumb = "150deg, #1d4ed8, #93c5fd" },
	{ id = "6", name = "hero-dark.png", dir = false, modified = "Today, 11:31", size = "2.1 MB", kind = "PNG Image", tags = { "Orange" }, thumb = "150deg, #0f172a, #334155" },
	{ id = "7", name = "main.luau", dir = false, modified = "Yesterday, 22:14", size = "4.8 KB", kind = "Luau Script", tags = {} },
	{ id = "8", name = "moonframe.toml", dir = false, modified = "Dec 13, 2026", size = "642 B", kind = "TOML Document", tags = {} },
	{ id = "9", name = "demo-capture.mov", dir = false, modified = "Dec 11, 2026", size = "48.6 MB", kind = "QuickTime Movie", tags = { "Red" }, thumb = "140deg, #7c2d12, #fb923c" },
	{ id = "10", name = "benchmarks.csv", dir = false, modified = "Dec 10, 2026", size = "184 KB", kind = "CSV Document", tags = { "Yellow" } },
	{ id = "11", name = "icon.png", dir = false, modified = "Dec 9, 2026", size = "312 KB", kind = "PNG Image", tags = {}, thumb = "135deg, #0f766e, #5eead4" },
	{ id = "12", name = "README.md", dir = false, modified = "Dec 8, 2026", size = "3.2 KB", kind = "Markdown Document", tags = {} },
}

local PHOTOS = loose {
	{ id = "p1", name = "hero-light.png", res = "2880 × 1800", size = "2.4 MB", grad = "150deg, #1d4ed8, #93c5fd", tag = "Orange" },
	{ id = "p2", name = "hero-dark.png", res = "2880 × 1800", size = "2.1 MB", grad = "150deg, #0f172a, #334155", tag = "Orange" },
	{ id = "p3", name = "demo-capture.mov", res = "1920 × 1080 · 0:24", size = "48.6 MB", grad = "140deg, #7c2d12, #fb923c", tag = "Red" },
	{ id = "p4", name = "icon.png", res = "1024 × 1024", size = "312 KB", grad = "135deg, #0f766e, #5eead4", tag = "Green" },
	{ id = "p5", name = "sidebar-material.png", res = "2560 × 1600", size = "1.8 MB", grad = "160deg, #312e81, #818cf8", tag = "Blue" },
	{ id = "p6", name = "columns-light.png", res = "2880 × 1800", size = "1.9 MB", grad = "155deg, #334155, #cbd5e1", tag = "Purple" },
}

------------------------------------------------------------------------
-- Shared chrome pieces

local function tag_dot(name: string)
	local color = TAG_COLORS[name] or "#6b7280"
	return ui.column {
		width = 8, height = 8,
		style = { background = color, radius = 999 },
	}
end

local function tag_dots(names: { string })
	if #names == 0 then
		return nil
	end
	local dots = {}
	for _, n in names do
		table.insert(dots, tag_dot(n))
	end
	return ui.row { gap = "none", align = "center", hug = true, style = { gap = 3 }, table.unpack(dots) }
end

local function side_row(icon: string?, label: string, opts: any?)
	local o = opts or {}
	return ui.row {
		gap = "small", align = "center", padding = "none",
		style = {
			padding = { 5, 8 },
			radius = 6,
			background = o.selected and "accent/16" or nil,
		},
		o.tag_color and tag_dot(o.tag_color) or (icon and ui.icon { icon, size = "small", tone = o.selected and "accent" or "muted" } or nil),
		ui.text { label, size = "small", weight = o.selected and "semibold" or nil, tone = o.selected and "accent" or nil, truncate = true },
		ui.spacer(),
		o.detail and ui.text { o.detail, size = "small", tone = "muted" } or nil,
		o.badge and ui.text { o.badge, size = "small", tone = "muted" } or nil,
	}
end

local function cabinet_sidebar(selected: string?)
	local active = selected or "Documents"
	return sidebar {
		width = 216,
		sections = loose {
			{ title = "Favorites", id = "favorites",
				side_row("clock", "Recents", { selected = active == "Recents" }),
				side_row("layout-grid", "Applications", { selected = active == "Applications" }),
				side_row("monitor", "Desktop", { selected = active == "Desktop" }),
				side_row("file-text", "Documents", { selected = active == "Documents" }),
				side_row("download", "Downloads", { badge = "3", selected = active == "Downloads" }),
				side_row("house", "penso", { selected = active == "Home" }),
			},
			{ title = "Locations", id = "locations",
				side_row("hard-drive", "Macintosh HD", { detail = "128 GB" }),
				side_row("cloud", "iCloud Drive"),
				side_row("disc", "Backup SSD", { detail = "Mounted" }),
			},
			{ title = "Tags", id = "tags",
				side_row(nil, "Red", { tag_color = "Red", badge = "4" }),
				side_row(nil, "Orange", { tag_color = "Orange", badge = "7" }),
				side_row(nil, "Blue", { tag_color = "Blue", badge = "12" }),
				side_row(nil, "Green", { tag_color = "Green", badge = "5" }),
				side_row(nil, "Purple", { tag_color = "Purple", badge = "2" }),
			},
		},
	}
end

local function cabinet_toolbar(title: string, mode: string, inspector_on: boolean?)
	return ui.row {
		gap = "small", align = "center", padding = "small",
		style = { padding = { 8, 12 } },
		ui.row { gap = "none", align = "center", hug = true, style = { gap = 2 },
			icon_button { icon = "chevron-left", tooltip = "Back (⌘[)", size = "small", msg = "back" },
			icon_button { icon = "chevron-right", tooltip = "Forward (⌘])", size = "small", msg = "forward" },
		},
		ui.text { title, weight = "semibold", size = "normal" },
		ui.spacer(),
		segmented {
			small = true,
			selected = mode,
			options = loose {
				{ id = "icons", label = "Icons", icon = "layout-grid" },
				{ id = "list", label = "List", icon = "list" },
				{ id = "columns", label = "Columns", icon = "columns-3" },
				{ id = "gallery", label = "Gallery", icon = "gallery-horizontal" },
			},
		},
		ui.spacer(),
		icon_button { icon = "arrow-up-down", tooltip = "Sort by Name", size = "small", msg = "sort" },
		icon_button { icon = "folder-plus", tooltip = "New Folder (⇧⌘N)", size = "small", msg = "mkdir" },
		icon_button {
			icon = "panel-right",
			tooltip = "Toggle Preview (⇧⌘P)",
			size = "small",
			variant = inspector_on and "solid" or nil,
			msg = "inspector",
		},
		search { id = "cabinet-search", placeholder = "Search", icon = true, shortcut = "cmd-f", width = 200 },
	}
end

local function cabinet_tabs(active: string)
	return ui.row {
		border = "bottom", surface = "muted", padding = "none",
		style = { padding = { 0, 8 } },
		tabs {
			variant = "underline",
			selected = active,
			tabs = loose {
				{ id = "moonframe", label = "moonframe", icon = "folder" },
				{ id = "downloads", label = "Downloads", icon = "download" },
				{ id = "screenshots", label = "Screenshots", icon = "image" },
			},
		},
		ui.spacer(),
		icon_button { icon = "plus", tooltip = "New Tab (⌘T)", size = "small", msg = "new-tab" },
	}
end

local function path_and_status(crumbs: { any }, status_left: string, extra_right: any?)
	return ui.column {
		gap = "none",
		ui.divider(),
		ui.row {
			padding = "none", align = "center", surface = "muted",
			style = { padding = { 4, 12 } },
			breadcrumbs { crumbs = crumbs },
		},
		ui.divider(),
		status_bar {
			separators = true,
			left = loose {
				{ text = status_left, tone = "muted" },
			},
			right = loose {
				extra_right or { text = "128.4 GB available", tone = "muted", mono = true },
			},
		},
	}
end

local function preview_stage(grad: string, title: string, subtitle: string, height: number)
	return ui.column {
		height = height, grow = height == 0,
		justify = "end", align = "start", padding = "normal",
		style = { gradient = grad, radius = 8 },
		ui.column {
			gap = "none", hug = true,
			style = { background = "#000000", radius = 6, padding = { 6, 10 }, gap = 2 },
			ui.text { title, weight = "semibold", size = "small", style = { color = "#ffffff" } },
			ui.text { subtitle, size = "small", style = { color = "#cbd5e1" } },
		},
	}
end

local function inspector_pane(item: any)
	return ui.column {
		width = 276, surface = "sidebar", border = "left", padding = "normal", gap = "normal",
		preview_stage(
			item.thumb or "150deg, #1d4ed8, #93c5fd",
			item.name,
			item.kind .. " · " .. item.size,
			164
		),
		ui.column {
			gap = "none", style = { gap = 2 },
			ui.text { item.name, weight = "semibold", size = "normal", truncate = true },
			ui.text { item.kind .. " — " .. item.size, size = "small", tone = "muted" },
		},
		ui.row {
			gap = "small", align = "center",
			pill { label = "Orange", tone = "warning" },
			pill { label = "Design", tone = "accent" },
		},
		ui.divider(),
		ui.text { "Information", size = "small", weight = "semibold", tone = "muted" },
		key_values {
			width = 88,
			rows = loose {
				{ "Created", "Dec 14, 2026 at 11:28" },
				{ "Modified", item.modified },
				{ "Dimensions", "2880 × 1800" },
				{ "Color profile", "Display P3" },
				{ "Where", "~/Documents/moonframe" },
			},
		},
		ui.spacer(),
		ui.divider(),
		ui.row {
			gap = "small",
			ui.button { "Quick Look", icon = "eye", small = true, variant = "outline", msg = "quicklook" },
			ui.button { "Open", icon = "external-link", small = true, variant = "primary", msg = "open" },
		},
		ui.row {
			gap = "small",
			ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", msg = "copy-path" },
			ui.button { "Trash", icon = "trash-2", small = true, variant = "ghost", msg = "trash" },
		},
	}
end

local DEFAULT_CRUMBS = loose {
	{ label = "Macintosh HD", icon = "hard-drive" },
	{ label = "Users" },
	{ label = "penso" },
	{ label = "Documents" },
	{ label = "moonframe" },
}

------------------------------------------------------------------------
-- A: List view + Inspector

local function list_rows()
	local rows = {}
	for _, f in FILES do
		table.insert(rows, {
			id = f.id,
			name = ui.row {
				gap = "small", align = "center",
				f.dir and ui.icon { f.open and "chevron-down" or "chevron-right", size = "small", tone = "muted" } or ui.column { width = 14, height = 14 },
				file_icon { name = f.name, dir = f.dir, open = f.open },
				ui.text { f.name, truncate = true },
				tag_dots(f.tags),
			},
			modified = f.modified,
			size = f.size,
			kind = f.kind,
		})
	end
	return rows
end

local function list_view()
	local main = table_view {
		grow = true,
		zebra = true,
		sortable = true,
		sort = "name",
		selected = "5",
		columns = loose {
			{ key = "name", title = "Name" },
			{ key = "modified", title = "Date Modified", width = 160, muted = true },
			{ key = "size", title = "Size", width = 92, align = "right", mono = true, muted = true },
			{ key = "kind", title = "Kind", width = 160, muted = true },
		},
		rows = list_rows(),
	}

	return ui.column {
		grow = true, gap = "none",
		cabinet_toolbar("moonframe", "list", true),
		ui.divider(),
		cabinet_tabs("moonframe"),
		ui.row {
			grow = true, gap = "none",
			ui.column { width = 216, surface = "sidebar", border = "right", cabinet_sidebar("Documents") },
			ui.column { grow = true, gap = "none", main },
			inspector_pane(FILES[5]),
		},
		path_and_status(DEFAULT_CRUMBS, "12 items, 1 selected (2.4 MB)"),
	}
end

------------------------------------------------------------------------
-- B: Column view (Miller columns)

local function miller_column(items: { any }, width: number)
	local rows = {}
	for _, it in items do
		table.insert(rows, ui.row {
			gap = "small", align = "center", padding = "none",
			style = {
				padding = { 5, 10 },
				radius = 6,
				background = it.selected and "accent/18" or nil,
			},
			file_icon { name = it.name, dir = it.dir },
			ui.text {
				it.name,
				truncate = true,
				weight = it.selected and "semibold" or nil,
				tone = it.selected and "accent" or nil,
			},
			ui.spacer(),
			it.dir and ui.icon { "chevron-right", size = "small", tone = "muted" } or nil,
		})
	end
	return ui.column {
		width = width, border = "right", padding = "small", gap = "none", style = { gap = 2 },
		table.unpack(rows),
	}
end

local function column_view()
	local col1 = miller_column(loose {
		{ name = "Applications", dir = true },
		{ name = "Desktop", dir = true },
		{ name = "Documents", dir = true, selected = true },
		{ name = "Downloads", dir = true },
		{ name = "Movies", dir = true },
		{ name = "Pictures", dir = true },
	}, 190)

	local col2 = miller_column(loose {
		{ name = "Archive", dir = true },
		{ name = "Invoices", dir = true },
		{ name = "moonframe", dir = true, selected = true },
		{ name = "Notes", dir = true },
		{ name = "Receipts", dir = true },
		{ name = "Taxes 2026", dir = true },
	}, 190)

	local col3 = miller_column(loose {
		{ name = "Architecture", dir = true },
		{ name = "Design", dir = true },
		{ name = "Releases", dir = true },
		{ name = "cabinet-plan.md", dir = false, selected = true },
		{ name = "hero-light.png", dir = false },
		{ name = "hero-dark.png", dir = false },
		{ name = "main.luau", dir = false },
		{ name = "moonframe.toml", dir = false },
		{ name = "demo-capture.mov", dir = false },
		{ name = "README.md", dir = false },
	}, 220)

	local preview_col = ui.column {
		grow = true, padding = "large", gap = "normal",
		ui.column {
			padding = "normal", gap = "small", surface = "muted", border = "all",
			style = { radius = 8 },
			ui.text { "# Cabinet: a local file browser", weight = "semibold", size = "normal" },
			ui.text { "A local file browser inspired by macOS Finder, built as an example app in apps/cabinet on top of a reusable native filesystem provider (crates/moonframe-fs).", size = "small", tone = "muted" },
			ui.text { "- Native macOS feel (hidden titlebar, translucent sidebar, Quick Look)", size = "small", tone = "muted" },
			ui.text { "- 120 Hz performance (FSEvents push updates, virtualized ui.list)", size = "small", tone = "muted" },
			ui.text { "- Safe by default (system Trash, explicit writers)", size = "small", tone = "muted" },
		},
		ui.column {
			gap = "none", style = { gap = 2 },
			ui.text { "cabinet-plan.md", weight = "semibold", size = "large" },
			ui.text { "Markdown Document — 12 KB", size = "small", tone = "muted" },
		},
		key_values {
			width = 96,
			rows = loose {
				{ "Created", "Dec 14, 2026 at 16:40" },
				{ "Modified", "Today, 16:48" },
				{ "Lines", "218 lines · 1,420 words" },
				{ "Tags", "Blue, Green" },
			},
		},
		ui.row {
			gap = "small",
			ui.button { "Open in Editor", icon = "external-link", small = true, variant = "primary", msg = "open" },
			ui.button { "Quick Look", icon = "eye", small = true, variant = "outline", msg = "quicklook" },
			ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", msg = "copy-path" },
		},
	}

	return ui.column {
		grow = true, gap = "none",
		cabinet_toolbar("moonframe", "columns", false),
		ui.divider(),
		ui.row {
			grow = true, gap = "none",
			ui.column { width = 216, surface = "sidebar", border = "right", cabinet_sidebar("Documents") },
			col1,
			col2,
			col3,
			preview_col,
		},
		path_and_status(loose {
			{ label = "Macintosh HD", icon = "hard-drive" },
			{ label = "penso" },
			{ label = "Documents" },
			{ label = "moonframe" },
			{ label = "cabinet-plan.md" },
		}, "12 items, 1 selected (12 KB)"),
	}
end

------------------------------------------------------------------------
-- C: Icon view (grid)

local function icon_tile(f: any, selected: boolean?)
	local thumb = f.thumb and ui.column {
		width = 112, height = 80,
		style = { gradient = f.thumb, radius = 6 },
	} or ui.column {
		width = 112, height = 80, justify = "center", align = "center",
		surface = "muted",
		style = { radius = 6 },
		file_icon { name = f.name, dir = f.dir, open = f.open },
	}

	return ui.column {
		width = 148, padding = "small", gap = "small", align = "center",
		border = selected and "all" or nil,
		style = {
			radius = 8,
			background = selected and "accent/16" or nil,
			border_color = selected and "accent/50" or nil,
		},
		thumb,
		ui.row {
			gap = "small", align = "center", hug = true,
			tag_dots(f.tags),
			ui.text {
				f.name,
				size = "small",
				weight = selected and "semibold" or nil,
				tone = selected and "accent" or nil,
				truncate = true,
			},
		},
		ui.text { f.dir and "Folder" or f.size, size = "small", tone = "muted" },
	}
end

local function icon_view()
	local row1 = ui.row { gap = "normal", icon_tile(FILES[1]), icon_tile(FILES[2]), icon_tile(FILES[3]), icon_tile(FILES[4]), icon_tile(FILES[5], true), icon_tile(FILES[6]) }
	local row2 = ui.row { gap = "normal", icon_tile(FILES[7]), icon_tile(FILES[8]), icon_tile(FILES[9]), icon_tile(FILES[10]), icon_tile(FILES[11]), icon_tile(FILES[12]) }

	return ui.column {
		grow = true, gap = "none",
		cabinet_toolbar("moonframe", "icons", false),
		ui.divider(),
		ui.row {
			grow = true, gap = "none",
			ui.column { width = 216, surface = "sidebar", border = "right", cabinet_sidebar("Documents") },
			ui.column {
				grow = true, padding = "large", gap = "large",
				row1,
				row2,
			},
		},
		ui.divider(),
		ui.row {
			padding = "none", align = "center", surface = "muted",
			style = { padding = { 4, 12 } },
			breadcrumbs { crumbs = DEFAULT_CRUMBS },
			ui.spacer(),
			ui.text { "12 items, 1 selected · 128.4 GB available", size = "small", tone = "muted" },
			ui.spacer(),
			slider { label = "Size", inline = true, value = 56, label_width = 32, width = 140 },
		},
	}
end

------------------------------------------------------------------------
-- D: Gallery view

local function filmstrip_item(p: any, selected: boolean?)
	return ui.column {
		width = 116, gap = "none", align = "center", padding = "none",
		border = selected and "all" or nil,
		style = {
			padding = 4,
			gap = 4,
			radius = 8,
			background = selected and "accent/20" or nil,
			border_color = selected and "accent" or nil,
		},
		ui.column { width = 104, height = 64, style = { gradient = p.grad, radius = 5 } },
		ui.text { p.name, size = "small", truncate = true, tone = selected and "accent" or "muted" },
	}
end

local function gallery_view()
	local strip = {}
	for i, p in PHOTOS do
		table.insert(strip, filmstrip_item(p, i == 1))
	end

	return ui.column {
		grow = true, gap = "none",
		cabinet_toolbar("Screenshots", "gallery", true),
		ui.divider(),
		ui.row {
			grow = true, gap = "none",
			ui.column { width = 216, surface = "sidebar", border = "right", cabinet_sidebar("Desktop") },
			ui.column {
				grow = true, gap = "none",
				ui.column {
					grow = true, padding = "large", justify = "center",
					preview_stage(PHOTOS[1].grad, PHOTOS[1].name, PHOTOS[1].res .. " · " .. PHOTOS[1].size, 0),
				},
				ui.divider(),
				ui.row {
					gap = "small", padding = "small", align = "center", justify = "center", surface = "muted",
					table.unpack(strip),
				},
			},
			inspector_pane(FILES[5]),
		},
		path_and_status(loose {
			{ label = "Macintosh HD", icon = "hard-drive" },
			{ label = "penso" },
			{ label = "Desktop" },
			{ label = "Screenshots" },
		}, "6 items, 1 selected (2.4 MB)"),
	}
end

------------------------------------------------------------------------
-- E: Quick Look overlay + Go to Folder dialog

local function quicklook_view()
	local ql_card = ui.column {
		width = 760, surface = "background", border = "all", gap = "none",
		style = { radius = 12, shadow = { color = "#000000/20", y = 12, blur = 28 } },
		ui.row {
			gap = "small", align = "center", padding = "normal", border = "bottom",
			ui.text { "hero-light.png", weight = "semibold" },
			ui.text { "2880 × 1800 · 2.4 MB", size = "small", tone = "muted" },
			ui.spacer(),
			ui.button { "Open with Preview", icon = "external-link", small = true, variant = "primary", msg = "open" },
			icon_button { icon = "x", tooltip = "Close (Space)", size = "small", msg = "close" },
		},
		ui.column {
			padding = "normal", gap = "normal",
			preview_stage(
				"150deg, #1d4ed8, #93c5fd",
				"hero-light.png",
				"PNG Image · 2880 × 1800 · Display P3 · 2.4 MB",
				380
			),
			ui.row {
				gap = "normal", align = "center",
				pill { label = "Orange", tone = "warning" },
				ui.text { "~/Documents/moonframe/hero-light.png", size = "small", tone = "muted", style = { font = "mono" } },
				ui.spacer(),
				ui.text { "Space to close · ← → to step", size = "small", tone = "muted" },
			},
		},
		ui.row {
			gap = "small", align = "center", padding = "small", border = "top", surface = "muted",
			style = { padding = { 8, 12 } },
			icon_button { icon = "chevron-left", tooltip = "Previous (←)", size = "small", msg = "prev" },
			ui.text { "5 of 12", size = "small", tone = "muted" },
			icon_button { icon = "chevron-right", tooltip = "Next (→)", size = "small", msg = "next" },
			ui.spacer(),
			ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", msg = "copy-path" },
			ui.button { "Share", icon = "share", small = true, variant = "outline", msg = "share" },
		},
	}

	return ui.column {
		grow = true, gap = "none",
		cabinet_toolbar("moonframe", "list", false),
		ui.divider(),
		ui.column {
			grow = true, justify = "center", align = "center", surface = "muted", padding = "large",
			ql_card,
		},
		path_and_status(DEFAULT_CRUMBS, "Quick Look — 12 items, 1 selected"),
	}
end

return {
	ask = "Cabinet: a local file browser inspired by macOS Finder (plans/cabinet.md)",
	width = 1360,
	variants = {
		{ name = "List + Inspector", note = "Classic Finder list view with tabs, sidebar, sortable columns, tag dots, right preview pane, and path bar.", width = 1360, height = 820, body = list_view },
		{ name = "Columns (Miller)", note = "Four-pane Miller column navigation with inline markdown preview and metadata column.", width = 1360, height = 820, body = column_view },
		{ name = "Icons", note = "Grid of folders, documents, and thumbnail tiles with an icon-size slider in the bottom bar.", width = 1360, height = 800, body = icon_view },
		{ name = "Gallery", note = "Large preview stage over a thumbnail filmstrip with the inspector pane beside it.", width = 1360, height = 820, body = gallery_view },
		{ name = "Quick Look", note = "Space-key Quick Look overlay with prev/next stepping and Open With action.", width = 1120, height = 740, body = quicklook_view },
	},
}
