-- The user's folders, for the windows agents write: it places an instance of
-- Simple's own `folder-browser` mod, which alone hears what is in them
-- (a window can't read them itself, nor see what the mod shows).

type Props = { id: string?, path: string, mode: ("columns" | "list" | "grid")? }

-- An id for this folder in this window: the same name in another chat's window
-- would be the same instance. Its end, to read, and a number made from all.
local function id_of(id: string, path: string): string
	local all = `{id}\n{path}`
	local one, two = 5381, 52711
	for at = 1, #all do
		local byte = string.byte(all, at)
		one = bit32.band(one * 33 + byte, 0xffffffff)
		two = bit32.band(bit32.bxor(two * 31, byte), 0xffffffff)
	end
	local name = string.gsub(path, "[^%w]+", "-")
	return string.format("%s-%08x%08x", string.sub(name, -40), one, two)
end

return component {
	title = "Folder Window",
	category = "Simple",
	icon = "folder",
	description = "A private file manager with tabs, history, list, grid and columns, filtering, sorting and previews. The user can review a new folder or rename.",
	when = "The user asks to open, show or find a folder or a file on their computer. For a code project use `project-window`.",
	props = {
		["id"] = "an id of its own",
		["mode"] = "initial view: columns (default), list or grid. No selection, file data or actions are exposed to the caller.",
		["path"] = "the folder, absolute or from `~` (\"~/Downloads\"); or a file, shown picked in its folder",
	},
	example = { id = "example", path = "~/Downloads" },

	build = function(props: Props)
		local id = id_of(props.id or "folder", props.path)
		return ui.mount { "folder-browser", id = id, props = { id = id, path = props.path, mode = props.mode } }
	end,
}
