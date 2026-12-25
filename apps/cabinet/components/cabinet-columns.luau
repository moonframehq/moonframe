-- Miller Columns view for Cabinet: dense macOS Finder columns with blue
-- folders, neutral ancestor highlights, blue active selection, immediate
-- child-folder columns on selection, and an inline file preview column.

local folder = use "cabinet-folder"
local file_icon = use "file-icon"
local key_values = use "key-values"
local ctx_menu = use "cabinet-context-menu"

local function loose(list: { any }): { any }
	return list
end

local function column_pane(col: any, width: number, id: string, reveal: any, ctx: any)
	local entries = col.entries or {}
	local active_child = col.active_child
	local is_active_col = col.is_active == true
	local selection = if is_active_col then col.selection else nil
	local col_path = col.path or ""

	local function row(i: number)
		local entry = entries[i]
		local is_selected = active_child == entry.path or (selection ~= nil and selection[entry.path] ~= nil)
		local is_blue = is_selected and is_active_col
		local row_bg = if is_blue then "accent" elseif is_selected then "secondary" else nil
		local fg_style: Style? = if is_blue then { color = "#ffffff" } else nil
		local chev_style: Style? = if is_blue then { color = "#ffffffcc" } else nil
		local item_weight: Weight? = if is_selected then "medium" else nil
		local item_tone: Tone? = if not is_blue and entry.hidden then "muted" else nil
		local chev_tone: Tone? = if is_blue then nil else "muted"

		local item_row = ui.row {
			height = 22,
			gap = "small",
			align = "center",
			held = true,
			msg = {
				col_pick = entry.path,
				col_dir = col_path,
				col_index = i,
				is_dir = entry.dir == true,
			},
			carry = { move_path = entry.path, file_drag = true, directory = entry.dir == true or entry.package == true },
			carry_end = { drag_end = true },
			carry_label = entry.name,
			accept = if entry.dir then { drop_into = entry.path } else nil,
			drop = if entry.dir then { drop_into = entry.path } else nil,
			context = {
				ctx_open = entry.path,
				col_dir = col_path,
				index = i,
			},
			style = {
				margin = { 1, 2 },
				padding = { 0, 8, 0, 10 },
				radius = 6,
				background = row_bg,
			},
			if entry.dir then folder { width = 16 } else file_icon { name = entry.name, dir = false },
			ui.text {
				entry.name,
				size = "normal",
				weight = item_weight,
				tone = item_tone,
				truncate = true,
				style = fg_style,
			},
			ui.spacer(),
			entry.dir and ui.icon {
				"chevron-right",
				size = "small",
				tone = chev_tone,
				style = chev_style,
			} or nil,
		}
		if ctx and ctx.path == entry.path then
			return ctx_menu {
				open = true,
				entry = entry,
				count = ctx.count or 1,
				item_row,
			}
		end
		return item_row
	end

	-- Keyed by depth: a column grows in as you open a folder and shrinks
	-- away as you go back (the `cab-col` rule in style.luau).
	return ui.column {
		key = "c" .. id,
		class = "cab-col",
		width = width,
		border = "right",
		style = { padding = { 6, 6 } },
		if col.loading then ui.text { "Loading…", size = "small", tone = "muted", style = { padding = { 6, 10 } } }
		elseif #entries == 0 then ui.text { "Empty folder", size = "small", tone = "muted", style = { padding = { 6, 10 } } }
		else ui.list {
			id = "column-" .. id,
			grow = true,
			row_height = 24,
			count = #entries,
			row = row,
			range = if is_active_col then { viewport = "rows" } else nil,
			scroll_to = if is_active_col then reveal else nil,
		},
	}
end

local function inline_preview(preview: any, image: string?)
	if not preview or preview.dir then
		return ui.column { grow = true }
	end

	local stage
	if preview.preview_kind == "image" and image then
		stage = ui.column {
			height = 210,
			justify = "center",
			align = "center",
			ui.image { src = image, fit = "contain", height = 200 },
		}
	elseif preview.preview_kind == "text" and preview.text then
		stage = ui.column {
			height = 210,
			scroll = "y",
			padding = "normal",
			surface = "muted",
			border = "all",
			style = { radius = 8 },
			ui.text { string.sub(preview.text, 1, 1400), size = "small", style = { font = "mono" } },
		}
	else
		stage = ui.column {
			height = 140,
			justify = "center",
			align = "center",
			ui.column {
				width = 84,
				height = 104,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				file_icon { name = preview.name or "", dir = false },
			},
		}
	end

	local rows = loose {
		{ "Created", preview.created_label or "--" },
		{ "Modified", preview.modified_label or "--" },
		{ "Where", preview.parent or "--" },
	}
	local subtitle = (preview.kind or "Item") .. " — " .. (preview.size_label or "--")

	return ui.column {
		grow = true,
		scroll = "y",
		padding = "large",
		gap = "normal",
		stage,
		ui.column {
			gap = "none",
			style = { gap = 2 },
			ui.text { preview.name or "", weight = "semibold", size = "large", truncate = true },
			ui.text { subtitle, size = "small", tone = "muted" },
		},
		ui.divider(),
		key_values { width = 80, rows = rows },
		ui.row {
			gap = "small",
			ui.button {
				"Open",
				icon = "external-link",
				small = true,
				variant = "primary",
				msg = { open = preview.path },
				to = "provider:fs",
			},
			ui.button { "Quick Look", icon = "eye", small = true, variant = "outline", msg = "quicklook-toggle" },
			ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", copy = preview.path },
		},
	}
end

return component {
	title = "Cabinet Miller Columns",
	category = "Data",
	icon = "columns-3",
	description = "Side-by-side macOS Miller columns with live child folder columns and an inline file preview column.",
	when = "Cabinet's Columns view.",
	props = {
		chain = "ordered list of { path, active_child, is_active, loading?, entries, selection? }",
		preview = "selected file preview table",
		image = "cached preview image path",
		reveal = "optional row index to scroll into view in the active column",
	},
	example = { chain = {} },
	build = function(props: any)
		local chain = props.chain or {}
		local ctx = if props.context_path then {
			path = props.context_path,
			count = props.selection_count or 1,
		} else nil
		local panes: { Child } = {}
		for i, col in chain do
			table.insert(panes, column_pane(col, 224, tostring(i), props.reveal, ctx))
		end
		table.insert(panes, inline_preview(props.preview, props.image))

		return ui.row {
			grow = true,
			scroll = "x",
			gap = "none",
			table.unpack(panes),
		}
	end,
}
