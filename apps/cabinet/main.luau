-- Cabinet's shell: full-height left sidebar (under traffic lights) beside the
-- right workspace (macOS toolbar, file browser + optional preview inspector,
-- and compact bottom path + status bar).

local icon_button = use "icon-button"
local menu = use "menu"

local VIEW_MODES: { { id: string, icon: string, tooltip: string } } = {
	{ id = "icons", icon = "layout-grid", tooltip = "as Icons (⌘1)" },
	{ id = "list", icon = "list", tooltip = "as List (⌘2)" },
	{ id = "columns", icon = "columns-3", tooltip = "as Columns (⌘3)" },
	{ id = "gallery", icon = "gallery-horizontal", tooltip = "as Gallery (⌘4)" },
}

-- Only a pinned storage map keeps its scope across navigation. In particular,
-- a chat must not silently follow the user into another folder.
type Tool = { id: string, title: string, icon: string, target: string }
local TOOLS: { Tool } = {
	{ id = "storage", title = "Storage Map", icon = "chart-pie", target = "diskmap" },
	{ id = "search", title = "Search Folder", icon = "search", target = "catalog" },
	{ id = "history", title = "Recent Changes", icon = "history", target = "catalog" },
	{ id = "media", title = "Media Preview", icon = "film", target = "media" },
	{ id = "developer", title = "Developer", icon = "git-branch", target = "developer" },
	{ id = "assistant", title = "Ask Cabinet", icon = "message-square", target = "assistant" },
}

local function tool_for(id: string?): Tool?
	for _, tool in TOOLS do
		if tool.id == id then return tool end
	end
	return nil
end

local MENUS: { { title: string, items: { any } } } = {
	{ title = "File", items = {
		{ label = "New Window", command = "new-window", shortcut = "secondary-n" },
		{ label = "New Tab", msg = "new-tab", to = "tabs", shortcut = "secondary-t" },
		{ label = "Close Tab", msg = "close-tab", to = "tabs", shortcut = "secondary-w" },
		"-",
		{ label = "New Folder…", msg = "new-folder-open", to = "browser", shortcut = "secondary-shift-n" },
		"-",
		{ label = "Open", msg = "open-selected", to = "browser", shortcut = "secondary-o" },
		{ label = "Open With…", msg = "open-with", to = "browser" },
		{ label = "Show Original", msg = "show-original", to = "browser", shortcut = "secondary-r" },
		{ label = "Show Package Contents", msg = "package-contents", to = "browser" },
		{ label = "Quick Look", msg = "quicklook-toggle", to = "browser", shortcut = "space" },
		{ label = "Get Info", msg = "ctx-get-info", to = "browser", shortcut = "secondary-i" },
		"-",
		{ label = "Rename…", msg = "rename-open", to = "browser" },
		{ label = "Duplicate", msg = "duplicate-selected", to = "browser", shortcut = "secondary-d" },
		{ label = "Move to Trash", msg = "trash-selected", to = "browser", shortcut = "secondary-backspace" },
		"-",
		{ label = "Put Back", msg = "put-back", to = "browser" },
		{ label = "Put Back Last Batch", msg = "put-back-last", to = "browser" },
		{ label = "Refresh", msg = "refresh", to = "browser" },
	} },
	{ title = "Edit", items = {
		{ label = "Undo File Operation", msg = "undo-files", to = "browser", shortcut = "secondary-z" },
		{ label = "Redo File Operation", msg = "redo-files", to = "browser", shortcut = "secondary-shift-z" },
		"-",
		{ label = "Copy Item", msg = "copy-selected", to = "browser", shortcut = "secondary-c" },
		{ label = "Copy as Pathname", msg = "copy-pathnames", to = "browser", shortcut = "secondary-alt-c" },
		{ label = "Paste Item", msg = "paste-here", to = "browser", shortcut = "secondary-v" },
		{ label = "Move Item Here", msg = "move-here", to = "browser", shortcut = "secondary-alt-v" },
		"-",
		{ label = "Select All", msg = "select-all", to = "browser", shortcut = "secondary-a" },
		{ label = "Deselect All", msg = "deselect-all", to = "browser", shortcut = "secondary-alt-a" },
	} },
	{ title = "View", items = {
		{ label = "as Icons", msg = { mode = "icons" }, shortcut = "secondary-1", checked = { mode = "icons" } },
		{ label = "as List", msg = { mode = "list" }, shortcut = "secondary-2", checked = { mode = "list" } },
		{ label = "as Columns", msg = { mode = "columns" }, shortcut = "secondary-3", checked = { mode = "columns" } },
		{ label = "as Gallery", msg = { mode = "gallery" }, shortcut = "secondary-4", checked = { mode = "gallery" } },
		"-",
		{ label = "Show or Hide Sidebar", msg = "toggle-sidebar", shortcut = "secondary-alt-s" },
		{ label = "Show or Hide Preview", msg = "toggle-inspector", shortcut = "secondary-shift-p" },
		"-",
		{ label = "Show or Hide Hidden Files", msg = "toggle-hidden", to = "browser", shortcut = "secondary-shift-." },
		"-",
		{ label = "Sort by Name", msg = { sort = "name" }, to = "browser" },
		{ label = "Sort by Date Modified", msg = { sort = "modified" }, to = "browser" },
		{ label = "Sort by Size", msg = { sort = "size" }, to = "browser" },
		{ label = "Sort by Kind", msg = { sort = "kind" }, to = "browser" },
	} },
	{ title = "Go", items = {
		{ label = "Back", msg = "back", to = "browser", shortcut = "secondary-[" },
		{ label = "Forward", msg = "forward", to = "browser", shortcut = "secondary-]" },
		{ label = "Enclosing Folder", msg = "up", to = "browser", shortcut = "secondary-up" },
		"-",
		{ label = "Go to Folder…", msg = "goto-open", to = "browser", shortcut = "secondary-shift-g" },
		"-",
		{ label = "Home", msg = { go = "~" }, to = "browser", shortcut = "secondary-shift-h" },
		{ label = "Desktop", msg = { go = "~/Desktop" }, to = "browser", shortcut = "secondary-shift-d" },
		{ label = "Documents", msg = { go = "~/Documents" }, to = "browser", shortcut = "secondary-shift-o" },
		{ label = "Downloads", msg = { go = "~/Downloads" }, to = "browser", shortcut = "secondary-alt-l" },
		{ label = "Applications", msg = { go = "/Applications" }, to = "browser", shortcut = "secondary-shift-a" },
		{ label = "Utilities", msg = { go = "/System/Applications/Utilities" }, to = "browser", shortcut = "secondary-shift-u" },
	} },
	{ title = "Window", items = {
		{ label = "Show Next Tab", msg = "next-tab", to = "tabs", shortcut = "ctrl-tab" },
		{ label = "Show Previous Tab", msg = "prev-tab", to = "tabs", shortcut = "ctrl-shift-tab" },
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
}

local tools_menu: { any } = {}
for _, tool in TOOLS do
	table.insert(tools_menu, { label = tool.title, msg = { tool = tool.id } })
end
table.insert(MENUS, { title = "Tools", items = tools_menu })

type State = {
	path: string,
	tool: string?,
	storage_pinned: boolean,
	picker: boolean,
	mode: string,
	sidebar: boolean,
	inspector: boolean,
	searching: boolean,
	query: string,
}

local function switch_tool(state: State, id: string?, path_override: string?): { any }
	local sends: { any } = {}
	local prior = tool_for(state.tool)
	local next_tool = if path_override ~= nil or id ~= state.tool then tool_for(id) else nil
	state.picker = false
	-- Retarget an open map without discarding its zoom or restarting the same scan.
	if state.tool == "storage" and id == "storage" and path_override then
		return { { to = "diskmap", msg = { view = "storage", path = path_override } } }
	end
	if prior then
		state.storage_pinned = false
		table.insert(sends, { to = prior.target, msg = "close" })
		table.insert(sends, { to = "browser", msg = { tool = false } })
	end
	state.tool = if next_tool then next_tool.id else nil
	if next_tool then
		if state.inspector then
			state.inspector = false
			table.insert(sends, { to = "browser", msg = { inspector = false } })
		end
		if next_tool.id ~= "media" then
			local target_path = if path_override and path_override ~= "" then path_override else state.path
			table.insert(sends, { to = next_tool.target, msg = { view = next_tool.id, path = target_path, mcp = next_tool.id == "assistant" } })
		end
		table.insert(sends, { to = "browser", msg = { tool = next_tool.id } })
	end
	return sends
end

local function folder_title(path: string?): string
	if not path or path == "" then
		return "Cabinet"
	end
	if path == "/" then
		return "Macintosh HD"
	end
	return string.match(path, "([^/\\]+)[/\\]*$") or path
end

return mod {
	window = {
		titlebar = "hidden",
		traffic_lights = { x = 18, y = 18 },
		size = { width = 1200, height = 780 },
	},

	about = {
		version = "0.2",
		description = "Cabinet is a local file browser inspired by macOS Finder.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = MENUS,
	subscribe = { "provider/fs" },

	keys = {
		["secondary-f"] = "open-search",
	},

	init = function(previous: State?): State
		return {
			mode = if previous and previous.mode then previous.mode else "list",
			sidebar = if previous and previous.sidebar ~= nil then previous.sidebar else true,
			inspector = if previous and previous.inspector ~= nil then previous.inspector else false,
			searching = false,
			query = "",
			path = "",
			storage_pinned = false,
			picker = false,
		}
	end,

	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.topic == "provider/fs" then
			local path = if msg.value then msg.value.path or "" else ""
			if path ~= state.path then
				state.path = path
				if state.storage_pinned then return state end
				return state, switch_tool(state, nil)
			end
			return state
		elseif msg == "tools" or msg == "dismiss-tools" then
			state.picker = msg == "tools" and not state.picker
			return state
		elseif type(msg) == "table" and msg.action == "desktop.play" and msg.id == "selection" then
			state.picker = false
			return state, { { to = "browser", msg = msg } }
		elseif msg == "toggle-hidden-menu" then
			state.picker = false
			return state, { { to = "browser", msg = "toggle-hidden" } }
		elseif msg == "close-tool" then
			return state, switch_tool(state, nil)
		elseif msg == "toggle-storage-pin" and state.tool == "storage" then
			state.storage_pinned = not state.storage_pinned
			local sends: { any } = {}
			table.insert(sends, { to = "browser", msg = { tool = if state.storage_pinned then false else "storage" } })
			if not state.storage_pinned then
				table.insert(sends, { to = "browser", msg = "ctx-storage-map" })
			end
			return state, sends
		elseif type(msg) == "table" and msg.tool then
			if msg.tool == "storage" and not msg.path and state.tool ~= "storage" then
				return state, { { to = "browser", msg = "ctx-storage-map" } }
			end
			local path_override = if type(msg.path) == "string" then msg.path else nil
			return state, switch_tool(state, msg.tool, path_override)
		elseif msg == "toggle-sidebar" then
			state.sidebar = not state.sidebar
			return state
		elseif msg == "toggle-inspector" or msg == "open-inspector" then
			local sends = switch_tool(state, nil)
			state.inspector = if msg == "open-inspector" then true else not state.inspector
			table.insert(sends, { to = "browser", msg = { inspector = state.inspector } })
			return state, sends
		elseif type(msg) == "table" and msg.sync_view then
			state.mode = msg.sync_view
			state.query = msg.filter or ""
			state.searching = false
			if state.storage_pinned then return state end
			return state, switch_tool(state, nil)
		elseif type(msg) == "table" and msg.mode then
			local next_mode = tostring(msg.mode)
			if next_mode == "icons" or next_mode == "list" or next_mode == "columns" or next_mode == "gallery" then
				state.mode = next_mode
				return state, { { to = "browser", msg = { mode = next_mode } } }
			end
		elseif msg == "open-search" then
			state.searching = true
			return state
		elseif type(msg) == "table" and msg.query ~= nil then
			state.query = tostring(msg.value or msg.query)
			return state, { { to = "browser", msg = { filter = state.query } } }
		elseif msg == "clear-search" then
			state.query = ""
			state.searching = false
			return state, { { to = "browser", msg = { filter = "" } } }
		end
	end,

	view = function(state: State, app)
		local fs = app.fs
		local current = fs and fs.path or nil
		local show_hidden = fs and fs.show_hidden == true
		local show_inspector = state.inspector and state.mode ~= "columns"

		local function pill_btn(icon: string, tooltip: string, msg: any, to: string?, active: boolean?)
			return ui.row {
				class = "cab-pill-btn",
				width = 32,
				height = 28,
				justify = "center",
				align = "center",
				selected = active == true,
				tooltip = tooltip,
				msg = msg,
				to = to,
				ui.icon { icon, size = 16 },
			}
		end

		local nav_capsule = ui.row {
			class = "cab-pill",
			height = 34,
			align = "center",
			hug = true,
			style = { padding = { 3, 4 }, gap = 2 },
			pill_btn("chevron-left", "Back (⌘[)", "back", "browser"),
			pill_btn("chevron-right", "Forward (⌘])", "forward", "browser"),
		}

		local view_capsule_props: { [any]: any } = {
			class = "cab-pill",
			height = 34,
			align = "center",
			hug = true,
			style = { padding = { 3, 3 }, gap = 2 },
		}
		for _, opt in VIEW_MODES do
			local active = state.mode == opt.id
			table.insert(view_capsule_props, ui.row {
				class = if active then "cab-seg-active" else "cab-seg",
				width = 34,
				height = 28,
				justify = "center",
				align = "center",
				tooltip = opt.tooltip,
				msg = { mode = opt.id },
				ui.icon { opt.icon, size = 15 },
			})
		end
		local view_capsule = ui.row(view_capsule_props)

		local tool = tool_for(state.tool)
		local tool_items: { any } = {}
		if state.picker then
			if app.desktop and app.desktop.available and app.desktop.features.playback then
				table.insert(tool_items, {
					id = "play", label = "Play with Player", icon = "play",
					shortcut = "alt-cmd-p", msg = { action = "desktop.play", id = "selection" },
				})
				table.insert(tool_items, "separator")
			end
			for i, option in TOOLS do
				if i == 4 then
					table.insert(tool_items, "separator")
				end
				table.insert(tool_items, {
					id = option.id,
					label = option.title,
					icon = option.icon,
					checked = state.tool == option.id,
					msg = { tool = option.id },
				})
			end
			table.insert(tool_items, "separator")
			table.insert(tool_items, {
				id = "hidden",
				label = "Show Hidden Files",
				icon = if show_hidden then "eye" else "eye-off",
				checked = show_hidden,
				shortcut = "shift-cmd-.",
				msg = "toggle-hidden-menu",
			})
		end
		local actions_capsule = ui.row {
			class = "cab-pill",
			height = 34,
			align = "center",
			hug = true,
			style = { padding = { 3, 4 }, gap = 2 },
			pill_btn("folder-plus", "New Folder (⇧⌘N)", "new-folder-open", "browser"),
			pill_btn("panel-right", "Show or Hide Preview (⇧⌘P)", "toggle-inspector", nil, show_inspector),
			ui.popover {
				open = state.picker,
				dismiss = "dismiss-tools",
				side = "bottom",
				align = "end",
				gap = 6,
				width = 216,
				keys = { escape = "dismiss-tools" },
				style = { padding = 0, radius = 10 },
				content = menu { items = tool_items },
				pill_btn("ellipsis", "Actions & Tools", "tools", nil, tool ~= nil or state.picker),
			},
		}

		local search_open = state.searching or state.query ~= ""
		local search_control = if search_open
			then ui.row {
				class = "cab-pill",
				width = 200,
				height = 34,
				align = "center",
				style = { padding = { 0, 10 }, gap = 8 },
				ui.icon { "search", size = 15, tone = "muted" },
				ui.input {
					id = "cabinet-filter",
					value = state.query,
					placeholder = "Search",
					focus = true,
					grow = true,
					change = { query = "" },
					keys = { escape = "clear-search" },
					style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 0 } },
				},
				ui.row {
					class = "cab-pill-btn",
					width = 20,
					height = 20,
					justify = "center",
					align = "center",
					tooltip = "Clear Search (Esc)",
					msg = "clear-search",
					ui.icon { "x", size = 12, tone = "muted" },
				},
			}
			else ui.row {
				class = "cab-pill",
				width = 34,
				height = 34,
				justify = "center",
				align = "center",
				tooltip = "Search (⌘F)",
				msg = "open-search",
				ui.row {
					class = "cab-pill-btn",
					width = 28,
					height = 28,
					justify = "center",
					align = "center",
					ui.icon { "search", size = 15 },
				},
			}

		local toolbar = ui.row {
			height = 52,
			align = "center",
			drag = true,
			style = {
				padding = { 8, 16, 8, if state.sidebar then 16 else 84 },
				gap = 12,
			},
			not state.sidebar and ui.row {
				class = "cab-pill",
				width = 34,
				height = 34,
				justify = "center",
				align = "center",
				tooltip = "Show Sidebar (⌥⌘S)",
				msg = "toggle-sidebar",
				ui.row {
					class = "cab-pill-btn",
					width = 28,
					height = 28,
					justify = "center",
					align = "center",
					ui.icon { "panel-left", size = 16 },
				},
			} or nil,
			nav_capsule,
			ui.text { folder_title(current), size = 16, weight = "semibold", truncate = true },
			ui.spacer(),
			ui.row {
				align = "center",
				hug = true,
				style = { gap = 10 },
				view_capsule,
				actions_capsule,
				search_control,
			},
		}

		local workspace = ui.column {
			grow = true,
			gap = "none",
			toolbar,
			ui.mount "tabs",
			ui.hsplit {
				id = "cabinet-content-split",
				ui.pane {
					min = 420,
					ui.mount "browser",
				},
				ui.pane {
					size = if tool then 380 else 280,
					min = if tool then 310 else 220,
					max = 560,
					fixed = true,
					visible = show_inspector or tool ~= nil,
					surface = "sidebar",
					if tool then ui.column {
						grow = true, gap = "none",
						ui.row {
							align = "center", style = { padding = { 6, 12 } },
							ui.text { tool.title, weight = "semibold" }, ui.spacer(),
							if tool.id == "storage" then icon_button {
								icon = "pin", active = state.storage_pinned, msg = "toggle-storage-pin",
								tooltip = if state.storage_pinned then "Unpin and follow selection" else "Pin this map while browsing",
							} else nil,
							icon_button { icon = "x", tooltip = "Close", msg = "close-tool" },
						},
						ui.mount(tool.target),
					} else ui.mount "inspector",
				},
			},
			ui.mount "statusbar",
		}

		local shell = ui.hsplit {
			id = "cabinet-shell-split",
			divider = false,
			ui.pane {
				size = 220,
				min = 180,
				max = 280,
				fixed = true,
				visible = state.sidebar,
				surface = "background",
				ui.mount "sidebar",
			},
			ui.pane {
				min = 520,
				workspace,
			},
		}

		return ui.column {
			grow = true,
			gap = "none",
			shell,
		}
	end,
}
