-- The menu of a chat in Earlier Chats: `history_menu { data = true }` gives
-- the function that lists what is in it, for the chat's row and the folders.

type Row = { [string]: any }

local function menu_of(row: Row, folders: { any }): { any }
	local places: { any } = {}
	for _, folder in folders do
		table.insert(places, { id = `to:{folder.id}`, label = folder.name, icon = "folder", checked = row.folder == folder.id })
	end
	if #places > 0 then
		table.insert(places, { id = "no-folder", label = "No Folder", checked = not row.folder })
		table.insert(places, "separator")
	end
	table.insert(places, { id = "new-folder", label = "New Folder…", icon = "folder-plus" })
	return {
		{ id = "read", label = if row.unread then "Mark as Read" else "Mark as Unread", icon = if row.unread then "check" else "circle-dot" },
		{ id = "favorite", label = if row.favorite then "Remove from Favorites" else "Add to Favorites", icon = "star" },
		{ id = "move", label = "Move to", icon = "folder", items = places },
		"separator",
		{ id = "select", label = "Select", icon = "list-checks" },
		{ id = "delete", label = "Delete…", icon = "trash-2", danger = true },
	}
end

return component {
	title = "History Menu",
	category = "Simple",
	icon = "ellipsis",
	description = "What the menu of a chat in Earlier Chats offers; it draws nothing.",
	when = "Simple's `chat-history` only.",
	props = { ["data"] = "gives the function" },
	example = {},

	build = function(props: any): any
		return if props.data then menu_of else ui.text { "What a chat's menu offers", tone = "muted" }
	end,
}
