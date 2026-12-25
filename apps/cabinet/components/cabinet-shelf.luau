-- Shelf tray for Cabinet: items staged from any folder, carried between
-- folders, then copied or moved to the folder being browsed.

local icon_button = use "icon-button"

return component {
	title = "Cabinet Shelf",
	category = "Navigation",
	icon = "layers",
	description = "Tray of staged files that survives navigation, with copy/move-here, remove, and drop-to-add.",
	when = "Bottom of Cabinet's browser while the shelf holds items.",
	props = {
		items = "list of absolute paths on the shelf",
		selected_count = "number of items selected in the current folder",
		current = "folder being browsed (destination for copy/move here)",
	},
	example = { items = { "/Users/me/a.txt", "/Users/me/b.png" }, selected_count = 0 },
	build = function(props: any)
		local items = props.items or {}
		local chips: { any } = {}
		for i, path in items do
			local name = string.match(path, "([^/]+)/*$") or path
			table.insert(chips, ui.row {
				gap = "small",
				align = "center",
				carry = { move_path = path },
				carry_label = name,
				style = { padding = { 2, 4, 2, 8 }, radius = 6, background = "muted" },
				ui.icon { "file", size = "small", tone = "muted" },
				ui.text { name, size = "small", truncate = true },
				icon_button {
					icon = "x",
					tooltip = "Remove from shelf",
					size = "small",
					msg = { shelf_remove = path },
				},
			})
		end
		if #chips == 0 then
			table.insert(chips, ui.text {
				"Drop files here or press ⌘⇧E to shelve the selection",
				size = "small",
				tone = "muted",
			})
		end
		return ui.row {
			gap = "small",
			align = "center",
			border = "top",
			accept = { drop_shelf = true },
			style = { padding = { 6, 12 } },
			ui.icon { "layers", size = "small", tone = "muted" },
			ui.text { "Shelf (" .. tostring(#items) .. ")", size = "small", weight = "semibold" },
			ui.row { grow = true, gap = "small", align = "center", table.unpack(chips) },
			(props.selected_count or 0) > 0 and ui.button {
				"Add " .. tostring(props.selected_count),
				icon = "plus", small = true, variant = "ghost", msg = "shelf-add",
			} or nil,
			#items > 0 and ui.button { "Copy Here", icon = "copy", small = true, variant = "outline", msg = "shelf-copy" } or nil,
			#items > 0 and ui.button { "Move Here", icon = "folder-input", small = true, variant = "outline", msg = "shelf-move" } or nil,
			#items > 0 and ui.button { "Clear", small = true, variant = "ghost", msg = "shelf-clear" } or nil,
		}
	end,
}
