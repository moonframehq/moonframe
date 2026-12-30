-- The editor and shells keep their own state. This plain component keeps a
-- supplied changes view in the window's scope, so it can use arbitrary child
-- components, callbacks and window messages. Only layout goes in state.

local workspace = use "app-workspace"
local terminals = use "terminal-workspace"

type Props = {
	id: string,
	path: string,
	state: any,
	file: string?,
	layout: ("workbench" | "sessions")?,
	changes: (Element | ((path: string) -> Element))?,
	backend: TerminalBackend?,
	engine: TerminalEngine?,
}

return component {
	title = "Project Workspace",
	category = "Simple",
	icon = "panels-top-left",
	description = "Project shells beside the file tree and editor, with an optional changes view alongside or in a tab.",
	when = "A coding workbench or a session for a selected project. Use a git repository directly in ~/code, ~/dev, ~/src, ~/Projects or ~/work, as project-window requires.",
	props = {
		["id"] = "stable workspace name in this window",
		["path"] = "absolute project folder. Switch this to return to a project's editor and terminals",
		["state"] = "layout table kept by the window. In update, save each msg with a workspace field under that key as for app-workspace",
		["file"] = "initial project-relative file",
		["layout"] = "workbench (default) puts changes at the right. sessions shares the right pane between files and changes",
		["changes"] = "optional view or function(path) building a view only when shown. Its controls send directly to this window",
		["backend"] = "terminal-workspace backend (auto, herdr-core, tmux or pty)",
		["engine"] = "terminal-workspace emulator (alacritty or ghostty)",
	},
	usage = [[local project = use "project-workspace"
return mod {
	tab = { title = "Workbench", icon = "code" },
	init = function(previous) return previous or { layout = {} } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.workspace then
			state.layout[msg.workspace] = msg
		end
	end,
	view = function(state)
		return project {
			id = "dev", state = state.layout, layout = "sessions",
			path = "/Users/sam/code/ledger", file = "src/main.rs",
			changes = function(path)
				return ui.column { padding = "normal", ui.text(path), ui.text "Awaiting review" }
			end,
		}
	end,
}]],
	example = { id = "example", path = "/tmp/hello", state = {} },

	build = function(props: Props)
		local shells = {
			id = "shells", min = 230,
			view = terminals { id = props.id, cwd = props.path, backend = props.backend, engine = props.engine },
		}
		local files = {
			id = "files", title = "Files", min = 410,
			view = function()
				local available, project = pcall(use, "project-window")
				if not available then
					return ui.text "Turn on Project Editor in Settings → Plugins to browse files."
				end
				return project { path = props.path, file = props.file, terminal = false }
			end,
		}
		local changes = props.changes
		local panes: { any } = { shells, files }
		if changes then
			local review = {
				id = "changes", title = "Changes", size = 300, min = 200, fixed = true,
				view = function()
					return if type(changes) == "function" then changes(props.path) else changes
				end,
			}
			if props.layout == "sessions" then
				panes[2] = { id = "inspect", min = 410, tabs = { files, review } }
			else
				table.insert(panes, review)
			end
		end
		return workspace {
			id = props.id, state = props.state,
			root = { id = props.layout or "workbench", row = panes },
		}
	end,
}
