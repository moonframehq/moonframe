-- One project to work on: its files, the one picked, and a shell in its
-- folder. It reads through the `projects` provider, which finds git
-- repositories in the user's project folders (~/code, ~/dev, ~/src…).

local file_tree = use "file-tree"
local code = use "code"
local icon_button = use "icon-button"

type Props = { id: string?, path: string, file: string?, terminal: boolean? }

local PROJECTS = "provider:projects"

local function open_list(open: { [string]: boolean }): string
	local paths = { "" }
	for path, shown in open do
		if shown then
			table.insert(paths, path)
		end
	end
	table.sort(paths)
	return table.concat(paths, "\n")
end

local function look(props: Props, state: any): { any }
	return {
		{ to = PROJECTS, msg = { select = props.path } },
		{ to = PROJECTS, msg = { open = open_list(state.open), read = state.file or props.file or false, refresh = true } },
	}
end

return component {
	title = "Project Window",
	category = "Simple",
	icon = "code",
	description = "A project's files, the picked one with its syntax coloured, and a live shell in its folder.",
	when = "Creating or working on a code project. The folder must be a git repository directly in ~/code, ~/dev, ~/src, ~/Projects or ~/work, and be there before this shows.",
	props = {
		["id"] = "an id of its own",
		["path"] = "the project's folder, absolute",
		["file"] = "the file shown first, from the project's root (\"src/main.rs\")",
		["terminal"] = "false hides the shell",
	},
	example = { id = "example", path = "/tmp/hello", terminal = false },

	init = function(previous: any, props: Props)
		local state = previous or {}
		state.open = state.open or {}
		state.shell = state.shell ~= false
		if state.path ~= props.path then
			state.path = props.path
			state.open = {}
			state.file = props.file
			-- Show where the first file is.
			local folder = string.match(props.file or "", "^(.+)/[^/]+$")
			if folder then
				state.open[folder] = true
			end
		end
		return state, look(props, state)
	end,

	update = function(state: any, msg: any, props: Props)
		if msg == "look" then
			return state, look(props, state)
		elseif msg == "shell" then
			state.shell = not state.shell
			return state
		elseif type(msg) ~= "table" then
			return
		elseif msg.toggle then
			state.open[msg.toggle] = not state.open[msg.toggle] or nil
			return state, { { to = PROJECTS, msg = { open = open_list(state.open) } } }
		elseif msg.pick then
			state.file = msg.pick
			return state, { { to = PROJECTS, msg = { read = msg.pick } } }
		end
	end,

	build = function(props: Props, state: any, app: any)
		local projects = app and app.projects
		local current = projects and projects.current
		if projects == nil then
			-- The first look through many repositories takes a few seconds.
			return ui.row {
				grow = true,
				align = "center",
				justify = "center",
				ui.icon { name = "loader-circle", size = "small", spin = true },
				ui.text { "Looking through your projects…", tone = "muted" },
			}
		end
		if current == nil or current.path ~= props.path then
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				ui.text { `{props.path} is not among your projects yet`, tone = "muted", wrap = true },
				ui.button { "Look Again", small = true, variant = "outline", msg = "look" },
			}
		end
		local marks = {}
		for _, line in current.files or {} do
			local status, path = string.match(line, "^(%a)\t[^\t]*\t[^\t]*\t(.+)$")
			if status and path then
				marks[path] = status
			end
		end
		local file = projects.file
		local reading = file ~= nil and file.path == state.file
		local shown: any
		if state.file == nil then
			shown = ui.text { "Pick a file", tone = "muted" }
		elseif not reading then
			shown = nil
		elseif file.missing or file.binary then
			shown = ui.text { if file.missing then "This file is gone" else "Not a text file", tone = "muted" }
		end
		local source = if reading and shown == nil
			then code { lines = file.lines, path = file.path, total = file.total }
			else ui.column { grow = true, align = "center", justify = "center", shown }
		return ui.hsplit {
			id = "project",
			ui.pane {
				size = 210,
				min = 150,
				max = 420,
				fixed = true,
				gap = "none",
				ui.row {
					height = 34,
					shrink = false,
					align = "center",
					style = { padding = { 0, 6, 0, 14 } },
					ui.text { current.name, size = "small", weight = "semibold", truncate = true },
					ui.spacer(),
					props.terminal ~= false and icon_button { icon = "square-terminal", size = "small", tooltip = "Show or hide the shell", active = state.shell, msg = "shell" },
				},
				ui.column {
					grow = true,
					scroll = true,
					gap = "none",
					style = { padding = { 0, 6 } },
					file_tree { dirs = projects.dirs, open = state.open, selected = state.file, marks = marks },
				},
			},
			ui.pane {
				min = 260,
				ui.vsplit {
					id = "work",
					ui.pane { min = 120, gap = "none", source },
					ui.pane {
						size = 220,
						min = 90,
						fixed = true,
						visible = props.terminal ~= false and state.shell,
						ui.terminal { id = "shell", cwd = props.path },
					},
				},
			},
		}
	end,
}
