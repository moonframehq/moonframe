-- The command palette (⌘K) and Help > Keyboard Shortcuts (⌘/): every action
-- of the menus, the pages, the filters, and a torrent by name. Both list the
-- same table, ACTIONS, whose keys are the ones the shell's menus bind
-- (main.luau): the menus send from the shell, as a click there does, so a
-- key never runs through a mod's `update`.
--
-- A pick comes back from the palette under a key made at random when this
-- mod starts, never published: another mod cannot send it, so only the
-- user's pick in the palette here can start, stop or pause torrents. Each
-- mod runs in a Luau VM of its own, seeded apart, so no other mod sees or
-- reseeds the numbers it is made from.

local command_palette = use "command-palette"
local shortcuts = use "shortcuts"

type State = { open: boolean, keys: boolean, token: string }

type Action = {
	id: string,
	label: string,
	icon: string,
	group: string,
	shortcut: string?,
	to: string,
	msg: any,
}

local PROVIDER = "provider:torrent"
-- The most torrents listed by name, from the list as it is filtered.
local MOST_TORRENTS = 500

-- In the order the palette groups them while its field is empty.
local ACTIONS: { Action } = {
	{ id = "start", label = "Start", icon = "play", group = "Torrent", shortcut = "secondary-shift-s", to = PROVIDER, msg = { start = true } },
	{ id = "stop", label = "Stop", icon = "pause", group = "Torrent", shortcut = "secondary-.", to = PROVIDER, msg = { stop = true } },
	{ id = "reannounce", label = "Announce Again", icon = "refresh-cw", group = "Torrent", shortcut = "secondary-shift-a", to = PROVIDER, msg = { reannounce = true } },
	{ id = "recheck", label = "Check Files Again", icon = "list-checks", group = "Torrent", shortcut = "secondary-shift-c", to = PROVIDER, msg = { recheck = true } },
	{ id = "remove", label = "Remove…", icon = "trash-2", group = "Torrent", shortcut = "secondary-backspace", to = "toolbar", msg = "remove" },
	{ id = "pause-all", label = "Pause Everything", icon = "circle-pause", group = "Torrent", shortcut = "secondary-alt-.", to = PROVIDER, msg = { pause_all = true } },
	{ id = "resume-all", label = "Resume What Ran", icon = "circle-play", group = "Torrent", shortcut = "secondary-alt-r", to = PROVIDER, msg = { resume_all = true } },

	{ id = "select-all", label = "Select All Torrents", icon = "list-checks", group = "Selection", shortcut = "secondary-alt-a", to = PROVIDER, msg = { check_all = true } },
	{ id = "select-none", label = "Select None", icon = "list-x", group = "Selection", shortcut = "secondary-alt-shift-a", to = PROVIDER, msg = { check_all = false } },
	{ id = "find", label = "Find", icon = "search", group = "Selection", shortcut = "secondary-f", to = "toolbar", msg = "find" },

	{ id = "tab-general", label = "General", icon = "info", group = "Details", shortcut = "secondary-alt-1", to = PROVIDER, msg = { tab = "general" } },
	{ id = "tab-trackers", label = "Trackers", icon = "network", group = "Details", shortcut = "secondary-alt-2", to = PROVIDER, msg = { tab = "trackers" } },
	{ id = "tab-peers", label = "Peers", icon = "users", group = "Details", shortcut = "secondary-alt-3", to = PROVIDER, msg = { tab = "peers" } },
	{ id = "tab-files", label = "Files", icon = "folder", group = "Details", shortcut = "secondary-alt-4", to = PROVIDER, msg = { tab = "files" } },

	{ id = "page-torrents", label = "Torrents", icon = "layers", group = "Go to", shortcut = "secondary-1", to = "shell", msg = { activity = "torrents" } },
	{ id = "page-trackers", label = "Trackers", icon = "network", group = "Go to", shortcut = "secondary-2", to = "shell", msg = { activity = "trackers" } },
	{ id = "page-rss", label = "RSS", icon = "inbox", group = "Go to", shortcut = "secondary-3", to = "shell", msg = { activity = "rss" } },
	{ id = "page-library", label = "Library", icon = "hard-drive", group = "Go to", shortcut = "secondary-4", to = "shell", msg = { activity = "library" } },
	{ id = "page-automation", label = "Automation", icon = "workflow", group = "Go to", shortcut = "secondary-5", to = "shell", msg = { activity = "automation" } },
	{ id = "page-servers", label = "Servers", icon = "server", group = "Go to", shortcut = "secondary-6", to = "shell", msg = { activity = "servers" } },
	{ id = "toggle-left", label = "Show or Hide the Filters", icon = "panel-left", group = "Go to", shortcut = "secondary-s", to = "shell", msg = "toggle-left" },
	{ id = "toggle-bottom", label = "Show or Hide the Details", icon = "panel-bottom", group = "Go to", shortcut = "secondary-i", to = "shell", msg = "toggle-bottom" },

	{ id = "open-add", label = "Add Torrents…", icon = "plus", group = "File", shortcut = "secondary-o", to = "toolbar", msg = "open-add" },
	{ id = "open-create", label = "Create a Torrent…", icon = "square-pen", group = "File", shortcut = "secondary-n", to = "toolbar", msg = "open-create" },
	{ id = "import", label = "Import from qBittorrent…", icon = "download", group = "File", to = "toolbar", msg = "import" },
	{ id = "settings", label = "Settings…", icon = "settings", group = "File", shortcut = "secondary-,", to = "toolbar", msg = "settings" },

	{ id = "vpn", label = "VPN & Privacy…", icon = "shield", group = "Network", to = "statusbar", msg = "vpn-open" },
	{ id = "leak-check", label = "Run the Leak Check", icon = "shield-check", group = "Network", to = PROVIDER, msg = { leak_check = true } },
	{ id = "reconnect", label = "Reconnect", icon = "rotate-ccw", group = "Network", shortcut = "secondary-r", to = PROVIDER, msg = { reconnect = true } },

	{ id = "palette", label = "Command Palette", icon = "command", group = "Help", shortcut = "secondary-k", to = "palette", msg = "open" },
	{ id = "shortcuts", label = "Keyboard Shortcuts", icon = "keyboard", group = "Help", shortcut = "secondary-/", to = "palette", msg = "shortcuts" },
}

local FILTERS = {
	{ key = "status", kind = "status", title = "Status" },
	{ key = "categories", kind = "category", title = "Category" },
	{ key = "tags", kind = "tag", title = "Tag" },
	{ key = "trackers", kind = "tracker", title = "Tracker" },
}

local function find(id: string): Action?
	for _, action in ACTIONS do
		if action.id == id then
			return action
		end
	end
	return nil
end

-- The palette's rows: the actions, each filter, then the torrents by name.
local function commands(torrent: any): { any }
	local rows: { any } = {}
	local paused = torrent and torrent.paused or 0
	for _, action in ACTIONS do
		local row: any = { id = action.id, label = action.label, icon = action.icon, group = action.group, shortcut = action.shortcut }
		if action.id == "resume-all" then
			row.disabled = paused == 0
			row.disabled_reason = "Nothing was paused"
			row.detail = if paused > 0 then `{paused} paused` else nil
		end
		table.insert(rows, row)
	end
	local filters = torrent and torrent.filters
	for _, group in FILTERS do
		for _, item in (filters and filters[group.key]) or {} do
			if item.id ~= "" or item.count > 0 then
				table.insert(rows, {
					id = `filter:{group.kind}:{item.id}`,
					label = `{group.title}: {item.label}`,
					detail = tostring(item.count),
					icon = "list-filter",
					group = "Filter",
				})
			end
		end
	end
	local list = torrent and torrent.rows
	for index = 1, math.min(list and #list or 0, MOST_TORRENTS) do
		local row = list[index]
		table.insert(rows, { id = `torrent:{row.id}`, label = row.name, detail = row.status, icon = row.icon or "file", group = "Torrents" })
	end
	return rows
end

-- The shortcuts sheet: every action with a key, by group.
local function key_groups(): { any }
	local groups: { any } = {}
	local by_title: { [string]: any } = {}
	for _, action in ACTIONS do
		if action.shortcut then
			local group = by_title[action.group]
			if not group then
				group = { title = action.group, items = {} }
				by_title[action.group] = group
				table.insert(groups, group)
			end
			table.insert(group.items, { keys = action.shortcut, label = action.label })
		end
	end
	return groups
end

local KEY_GROUPS = key_groups()

-- What a pick sends, by its id.
local function send(id: string): { any }
	local kind, filter = string.match(id, "^filter:(%a+):(.*)$")
	if kind then
		return { { to = PROVIDER, msg = { filter = { kind = kind, id = filter } } }, { to = "shell", msg = { activity = "torrents" } } }
	end
	local hash = string.match(id, "^torrent:(.+)$")
	if hash then
		return { { to = PROVIDER, msg = { focus = hash } }, { to = "shell", msg = { activity = "torrents" } } }
	end
	local action = find(id)
	if not action then
		return {}
	end
	if action.to == "palette" then
		return {}
	end
	return { { to = action.to, msg = action.msg } }
end

local function token(): string
	return string.format("pick-%08x%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
end

return mod<<State>> {
	region = "status",
	title = "Command palette",

	init = function()
		return { open = false, keys = false, token = token() }
	end,

	update = function(state, msg)
		if msg == "open" then
			state.open = not state.open
			state.keys = false
		elseif msg == "shortcuts" then
			state.keys = not state.keys
			state.open = false
		elseif msg == "close" then
			state.open = false
		elseif msg == "close-keys" then
			state.keys = false
		elseif type(msg) == "table" and type(msg[state.token]) == "string" then
			local id = msg[state.token]
			state.open = false
			if id == "shortcuts" then
				state.keys = true
			end
			return state, send(id)
		end
		return state
	end,

	view = function(state, app)
		return ui.column {
			gap = "none",
			shrink = false,
			-- Built only while it shows: the torrents' names cost nothing
			-- while it is closed.
			state.open and command_palette {
				open = true,
				dismiss = "close",
				event = state.token,
				commands = commands(app.torrent),
				placeholder = "Run a command, pick a filter or find a torrent…",
			},
			state.keys and shortcuts {
				open = true,
				dismiss = "close-keys",
				groups = KEY_GROUPS,
				subtitle = "Start, stop and the other torrent actions work on the checked torrents, else the selected one.",
			},
		}
	end,
}
