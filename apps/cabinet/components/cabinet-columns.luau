-- Cabinet's Columns view: the toolbox's `file-columns` and `file-preview`,
-- with Cabinet's folder artwork, drags between folders and right-click menu.

local folder = use "cabinet-folder"
local file_icon = use "file-icon"
local file_columns = use "file-columns"
local file_preview = use "file-preview"
local ctx_menu = use "cabinet-context-menu"

local function icon(entry: any)
	return if entry.dir then folder { width = 16 } else file_icon { name = entry.name, dir = false }
end

return component {
	title = "Cabinet Miller Columns",
	category = "Data",
	icon = "columns-3",
	description = "Side-by-side macOS Miller columns with live child folder columns and an inline file preview column.",
	when = "Cabinet's Columns view.",
	props = {
		chain = "ordered list of `file-columns` columns: { path, child, active, loading?, entries, selection? }",
		preview = "selected file preview table",
		image = "cached preview image path",
		reveal = "optional row index to scroll into view in the active column",
	},
	example = { chain = {} },
	build = function(props: any)
		local context = props.context_path
		local function row(drawn: any, entry: any, index: number, column: any)
			local accepts = if entry.dir then { drop_into = entry.path } else nil
			drawn.msg = { col_pick = entry.path, col_dir = column.path, col_index = index, is_dir = entry.dir == true }
			drawn.carry = { move_path = entry.path, file_drag = true, directory = entry.dir == true or entry.package == true }
			drawn.carry_end = { drag_end = true }
			drawn.carry_label = entry.name
			drawn.accept, drawn.drop = accepts, accepts
			drawn.context = { ctx_open = entry.path, col_dir = column.path, index = index }
			local item = ui.row(drawn)
			if context == entry.path then
				return ctx_menu { open = true, entry = entry, count = props.selection_count or 1, item }
			end
			return item
		end

		local preview = props.preview
		if preview and preview.dir then
			preview = nil
		end
		return file_columns {
			columns = props.chain or {},
			-- The `cab-col` rule in style.luau: columns grow in and shrink away.
			class = "cab-col",
			reveal = props.reveal,
			range = { viewport = "rows" },
			icon = icon,
			row = row,
			after = preview and file_preview {
				file = preview,
				image = props.image,
				actions = {
					ui.button { "Open", icon = "external-link", small = true, variant = "primary", msg = { open = preview.path }, to = "provider:fs" },
					ui.button { "Quick Look", icon = "eye", small = true, variant = "outline", msg = "quicklook-toggle" },
					ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", copy = preview.path },
				},
			},
		}
	end,
}
