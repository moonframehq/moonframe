-- What takes the space on the user's disk, for the windows agents write: it
-- places an instance of Simple's own `disk-map` mod, which alone hears what is
-- there (a window can't read it itself, nor see what the mod shows).

type Props = { id: string?, path: string? }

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
	title = "Disk Window",
	category = "Simple",
	icon = "hard-drive",
	description = "What takes the space in a folder of the user's, measured live, as boxes to go into, each as large as what it holds.",
	when = "The user asks what takes the space on their computer or in a folder, or how to free some. To walk through a folder's files use `folder-window`.",
	props = {
		["id"] = "an id of its own",
		["path"] = "the folder to measure, absolute or from `~`; the home folder if left out",
	},
	example = { id = "example", path = "~" },

	build = function(props: Props)
		local path = props.path or "~"
		local id = id_of(props.id or "disk", path)
		return ui.mount { "disk-map", id = id, props = { id = id, path = path } }
	end,
}
