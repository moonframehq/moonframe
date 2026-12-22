-- One project to work on, for the windows agents write: it places an
-- instance of Simple's own `project-editor` mod, one for each project, which
-- reads and saves the files (a window can't do that itself).

type Props = { id: string?, path: string, file: string?, terminal: boolean? }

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
		local name = string.gsub(props.path, "[^%w]+", "-")
		return ui.mount {
			"project-editor",
			id = string.sub(name, -60),
			props = { path = props.path, file = props.file, terminal = props.terminal ~= false },
		}
	end,
}
