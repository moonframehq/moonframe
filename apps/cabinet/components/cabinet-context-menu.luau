-- macOS Finder-style right-click context menu for Cabinet rows and tiles.
-- Only wraps the active right-clicked element in a popover so large virtual
-- directories pay zero overlay overhead on idle rows.

local context_menu = use "context-menu"

local function finder_items(entry: any, count: number): { any }
	local plural = count > 1
	local is_dir = entry ~= nil and entry.dir == true
	local items: { any } = {
		{
			id = "open",
			label = "Open",
			icon = if is_dir then "folder-open" else "external-link",
			shortcut = "cmd-down",
			msg = "open-selected",
		},
		{
			id = "open-with", label = "Open With…", icon = "layout-grid",
			disabled = plural, msg = "open-with",
		},
		{
			id = "original", label = "Show Original", icon = "link",
			disabled = plural, shortcut = "cmd-r", msg = "show-original",
		},
		{
			id = "quicklook",
			label = "Quick Look",
			icon = "eye",
			shortcut = "space",
			msg = "quicklook-toggle",
		},
		"separator",
		{
			id = "trash",
			label = if plural then ("Move " .. tostring(count) .. " Items to Trash") else "Move to Trash",
			icon = "trash-2",
			shortcut = "cmd-backspace",
			danger = true,
			msg = "trash-selected",
		},
		"separator",
		{
			id = "info",
			label = "Get Info",
			icon = "info",
			shortcut = "cmd-i",
			msg = "ctx-get-info",
		},
		{
			id = "rename",
			label = "Rename…",
			icon = "pencil",
			shortcut = "enter",
			disabled = plural,
			msg = "rename-open",
		},
		{
			id = "duplicate",
			label = if plural then ("Duplicate " .. tostring(count) .. " Items") else "Duplicate",
			icon = "copy-plus",
			shortcut = "cmd-d",
			msg = "duplicate-selected",
		},
		"separator",
		{
			id = "copy",
			label = if plural then ("Copy " .. tostring(count) .. " Items") else "Copy",
			icon = "copy",
			shortcut = "cmd-c",
			msg = "copy-selected",
		},
		{
			id = "pathnames",
			label = if plural then "Copy as Pathnames" else "Copy as Pathname",
			icon = "link",
			shortcut = "cmd-alt-c",
			msg = "copy-pathnames",
		},
		{
			id = "shelf",
			label = "Add to Shelf",
			icon = "layers",
			shortcut = "shift-cmd-e",
			msg = "shelf-add",
		},
		"separator",
	}
	if entry and entry.package and not plural then
		table.insert(items, 2, { id = "contents", label = "Show Package Contents", icon = "folder", msg = "package-contents" })
	end
	if entry and string.match(entry.path or "", "/%.Trash/[^/]+$") then
		table.insert(items, 2, { id = "restore", label = "Put Back", icon = "undo", msg = "put-back" })
	end
	if is_dir and not entry.symlink and not plural then
		table.insert(items, {
			id = "storage-map",
			label = "Storage Map",
			icon = "chart-pie",
			msg = "ctx-storage-map",
		})
	end
	table.insert(items, {
		id = "new-folder",
		label = "New Folder",
		icon = "folder-plus",
		shortcut = "shift-cmd-n",
		msg = "new-folder-open",
	})
	return items
end

return component {
	title = "Cabinet Context Menu",
	category = "Overlays",
	icon = "ellipsis-vertical",
	description = "macOS Finder-style right-click context menu wrapping a Cabinet file or folder row.",
	when = "Right-clicking an item in Cabinet's List, Columns, Icons, or Gallery views.",
	props = {
		open = "true when this item's context menu is open",
		entry = "right-clicked entry ({ name, path, dir })",
		count = "number of selected items (default 1)",
	},
	example = {
		open = true,
		entry = { name = "Artwork", path = "/Users/demo/Artwork", dir = true },
		count = 1,
	},
	build = function(props: any)
		local child = props[1] or ui.item { "Artwork" }
		if props.open ~= true then
			return child
		end
		return context_menu {
			open = true,
			dismiss = "ctx-close",
			context = "ctx-close",
			width = 232,
			items = finder_items(props.entry, props.count or 1),
			child,
		}
	end,
}
