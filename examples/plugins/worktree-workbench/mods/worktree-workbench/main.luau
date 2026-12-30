-- Coding workbench beside any active worktree chat in Simple: Changes
-- (git-workspace), Files (project-window), and Terminal (terminal-workspace).
--
-- Lights up only for local worktree chats without a numbered window of their
-- own (`chat-<id>`) whose folder matches a git worktree in `app.projects`.

local diff_counts = use "diff-counts"
local empty_state = use "empty-state"
local icon_button = use "icon-button"
local segmented = use "segmented"
local worktree_lookup = use "worktree-workbench-lookup"

local lookup: any = worktree_lookup { data = true }

type TabId = "changes" | "files" | "terminal"

type State = {
	window: string?,
	tab: TabId,
	tabs: { [string]: TabId },
	dismissed: { [string]: boolean },
}

local VALID_TABS: { [string]: TabId } = {
	changes = "changes",
	files = "files",
	terminal = "terminal",
}

local TAB_OPTIONS = {
	{ id = "changes", label = "Changes", icon = "file-diff" },
	{ id = "files", label = "Files", icon = "folder-tree" },
	{ id = "terminal", label = "Terminal", icon = "square-terminal" },
}

-- Ephemeral provider snapshots used in `update` to decide `simple/stage`
-- without writing provider payloads into saved mod state or dirtying frames.
local latest_chats: any = nil
local latest_projects: any = nil
local published_window: string? = nil
local has_published = false

local function valid_tab(value: any): TabId?
	if type(value) ~= "string" then
		return nil
	end
	return VALID_TABS[value]
end

local function desired_window(state: State): string?
	local window = state.window
	if not window or state.dismissed[window] then
		return nil
	end
	local target = lookup.resolve(window, latest_chats, latest_projects)
	return if target then window else nil
end

local function sync_stage(state: State, force: boolean?): { any }?
	local want = desired_window(state)
	if not force and has_published and want == published_window then
		return nil
	end
	has_published = true
	published_window = want
	return {
		{
			to = "topic:simple/stage",
			msg = { windows = if want then { want } else {} },
		},
	}
end

local function unavailable(icon: string, title: string, message: string): Element
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		empty_state {
			icon = icon,
			title = title,
			message = message,
		},
	}
end

local function render_tab(active: TabId, path: string): Element
	if active == "files" then
		local ok, project_window: any = pcall(use, "project-window")
		if not ok then
			return unavailable(
				"code",
				"Project Editor is turned off",
				"Turn on Project Editor in Settings → Plugins to browse and edit files."
			)
		end
		return project_window { id = "worktree-workbench", path = path, terminal = false }
	elseif active == "terminal" then
		local ok, terminal_workspace: any = pcall(use, "terminal-workspace")
		if not ok then
			return ui.terminal { id = "worktree-workbench-shell", cwd = path }
		end
		return terminal_workspace { id = "worktree-workbench", cwd = path }
	end
	local ok, git_workspace: any = pcall(use, "git-workspace")
	if not ok then
		return unavailable(
			"git-branch",
			"Git Workspace unavailable",
			"Changes view requires Simple's git-workspace component."
		)
	end
	return git_workspace { id = "worktree-workbench", path = path }
end

local function render_header(window: string, target: any, active: TabId): Element
	local has_diff = target.added > 0 or target.deleted > 0 or target.files > 0
	return ui.row {
		class = "worktree-workbench-bar",
		align = "center",
		shrink = false,
		ui.row {
			grow = true,
			align = "center",
			gap = "small",
			ui.icon { name = "git-branch", size = "small", tone = "muted" },
			ui.text { target.repo, size = "small", weight = "semibold", truncate = true, tooltip = target.path },
			ui.text { "/", size = "small", tone = "muted" },
			ui.text { target.branch, size = "small", tone = "muted", truncate = true, tooltip = target.path },
			has_diff and diff_counts {
				added = target.added,
				removed = target.deleted,
				files = if target.files > 0 then target.files else nil,
			},
		},
		segmented {
			small = true,
			event = "tab",
			selected = active,
			options = TAB_OPTIONS,
		},
		icon_button {
			icon = "x",
			size = "small",
			tooltip = "Hide workbench for this chat",
			msg = { dismiss = window },
		},
	}
end

return mod<<State>> {
	region = "stage",
	title = "Worktree Workbench",
	-- Only our own header controls and the plugin's status-bar button may drive this mod.
	guarded = "package",
	subscribe = { "simple/chats", "provider/chat", "provider/projects" },

	styles = {
		[".worktree-workbench-bar"] = {
			padding = { 6, 10 },
			gap = 8,
			border = "bottom",
			border_color = "border",
			background = "background",
		},
		[".worktree-workbench-body"] = {
			background = "background",
		},
	},

	init = function(previous: any, _, restored: boolean)
		local tabs: { [string]: TabId } = {}
		if type(previous) == "table" and type(previous.tabs) == "table" then
			for key, value in previous.tabs do
				local picked = valid_tab(value)
				if type(key) == "string" and picked then
					tabs[key] = picked
				end
			end
		end
		local dismissed: { [string]: boolean } = {}
		if type(previous) == "table" and type(previous.dismissed) == "table" then
			for key, value in previous.dismissed do
				if type(key) == "string" and value == true then
					dismissed[key] = true
				end
			end
		end
		local default_tab = (type(previous) == "table" and valid_tab(previous.tab)) or "changes"
		local window = if not restored and type(previous) == "table" and type(previous.window) == "string"
			then previous.window
			else nil
		latest_chats = nil
		latest_projects = nil
		published_window = nil
		has_published = false
		local state: State = {
			window = window,
			tab = default_tab,
			tabs = tabs,
			dismissed = dismissed,
		}
		return state, sync_stage(state, true)
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return nil, nil
		end

		if msg.topic == "provider/chat" then
			latest_chats = msg.value
			local sends = sync_stage(state)
			if sends then
				return state, sends
			end
			return nil, nil
		end

		if msg.topic == "provider/projects" then
			latest_projects = msg.value
			local sends = sync_stage(state)
			if sends then
				return state, sends
			end
			return nil, nil
		end

		if msg.topic == "simple/chats" then
			local next_window = if type(msg.value) == "table" and type(msg.value.window) == "string"
				then msg.value.window
				else nil
			if next_window == state.window then
				local sends = sync_stage(state)
				if sends then
					return state, sends
				end
				return nil, nil
			end
			state.window = next_window
			return state, sync_stage(state)
		end

		if msg.tab ~= nil then
			local picked = valid_tab(msg.tab)
			if not picked then
				return nil, nil
			end
			state.tab = picked
			if state.window then
				state.tabs[state.window] = picked
			end
			return state, nil
		end

		if msg.dismiss ~= nil then
			local target = if type(msg.dismiss) == "string" then msg.dismiss else state.window
			if not target then
				return nil, nil
			end
			state.dismissed[target] = true
			return state, sync_stage(state)
		end

		if msg.toggle ~= nil then
			local target = if type(msg.toggle) == "string" then msg.toggle else state.window
			if not target then
				return nil, nil
			end
			if state.dismissed[target] then
				state.dismissed[target] = nil
			else
				state.dismissed[target] = true
			end
			return state, sync_stage(state)
		end

		if msg.open ~= nil then
			local target = if type(msg.open) == "string" then msg.open else state.window
			if not target then
				return nil, nil
			end
			state.dismissed[target] = nil
			return state, sync_stage(state)
		end

		return nil, nil
	end,

	view = function(state, app)
		local window = state.window
		if not window or state.dismissed[window] then
			return ui.row {}
		end
		local target = lookup.resolve(window, app.chat, app.projects)
		if not target then
			return ui.row {}
		end
		local active: TabId = state.tabs[window] or state.tab or "changes"
		return ui.column {
			class = "worktree-workbench-body",
			grow = true,
			gap = "none",
			render_header(window, target, active),
			ui.column {
				grow = true,
				gap = "none",
				render_tab(active, target.path),
			},
		}
	end,
}
