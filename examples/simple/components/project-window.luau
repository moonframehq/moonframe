-- One project to work on, for the windows agents write: it places an
-- instance of Simple's own `project-editor` mod, one for each project, which
-- reads and saves the files (a window can't do that itself).

type Props = { id: string?, path: string, file: string?, terminal: boolean? }

-- An id for the project at `path`: its end, to read, and a number made from
-- all of it, as `my-app` and `my_app` would read the same.
local function id_of(path: string): string
	local one, two = 5381, 52711
	for at = 1, #path do
		local byte = string.byte(path, at)
		one = bit32.band(one * 33 + byte, 0xffffffff)
		two = bit32.band(bit32.bxor(two * 31, byte), 0xffffffff)
	end
	local name = string.gsub(path, "[^%w]+", "-")
	return string.format("%s-%08x%08x", string.sub(name, -40), one, two)
end

return component {
	title = "Project Window",
	category = "Simple",
	icon = "code",
	description = "A project's files, a code editor for the picked one that saves what the user types, and a live shell in its folder.",
	when = "Creating or working on a code project. The folder must be a git repository directly in ~/code, ~/dev, ~/src, ~/Projects or ~/work, and be there before this shows.",
	props = {
		["id"] = "an id of its own",
		["path"] = "the project's folder, absolute",
		["file"] = "the file shown first, from the project's root (\"src/main.rs\")",
		["terminal"] = "false hides the shell",
	},
	example = { id = "example", path = "/tmp/hello", terminal = false },

	build = function(props: Props)
		-- By project, so another one starts afresh and this one stays.
		return ui.mount {
			"project-editor",
			id = id_of(props.path),
			props = { path = props.path, file = props.file, terminal = props.terminal ~= false },
		}
	end,
}
