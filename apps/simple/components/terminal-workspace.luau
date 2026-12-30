-- The host reuses a shell by owner and terminal id even when its cwd changes.
-- Give each project its own owner, like project-window does for its editor.
-- A tab change then affects only that project, and the same id in another
-- window belongs to that window. Only explicit terminal options cross over.

local sessions = use "terminal-sessions"

type Props = {
	id: string,
	cwd: string?,
	backend: TerminalBackend?,
	engine: TerminalEngine?,
}

-- Keep the instance name short and plain even for a long or Unicode path.
local function scope(id: string, cwd: string, backend: string, engine: string): string
	local key = `{#id}:{id}{cwd}\n{backend}\n{engine}`
	local one, two = 5381, 52711
	for at = 1, #key do
		local byte = string.byte(key, at)
		one = bit32.band(one * 33 + byte, 0xffffffff)
		two = bit32.band(bit32.bxor(two * 31, byte), 0xffffffff)
	end
	return string.format("shells-%08x%08x", one, two)
end

return component {
	title = "Terminal Workspace",
	category = "Simple",
	icon = "square-terminal",
	description = "Login shells in named tabs with nested splits, a focused pane per tab and saved divider positions.",
	when = "For a terminal window or the shells of one project. Switch cwd to switch projects. For files and an editor alongside, use project-workspace.",
	props = {
		["id"] = "stable name for this workspace in the window",
		["cwd"] = "starting folder, absolute or from ~ (default home). Keep the same spelling to return to its tabs",
		["backend"] = "auto (default), herdr-core, tmux or pty. The host picks an available backend. A pty starts fresh after quitting",
		["engine"] = "alacritty (default) or ghostty. Changing engine or backend opens a separate set of tabs",
	},
	usage = [[local terminals = use "terminal-workspace"
return mod {
	tab = { title = "Shells", icon = "square-terminal" },
	view = function()
		return terminals { id = "build", cwd = "~/code/ledger", backend = "auto" }
	end,
}
-- Click a terminal to type. Close asks before detaching a pane or tab.
-- Reopen brings it back. Exit the shell with Ctrl-D at its prompt to free it.
-- The host allows eight shells per workspace, including detached ones.]],
	example = { id = "example", cwd = "~" },

	build = function(props: Props)
		local cwd = props.cwd or "~"
		local backend = props.backend or "auto"
		local engine = props.engine or "alacritty"
		return sessions {
			id = scope(props.id, cwd, backend, engine),
			workspace = props.id, cwd = cwd, backend = backend, engine = engine,
		}
	end,
}
