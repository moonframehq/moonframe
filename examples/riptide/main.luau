-- Riptide's shell: a strip of pages on the left (Torrents, Trackers, RSS, Search, Library, Log),
-- the toolbar across the top, and the page. Torrents holds the filters, the
-- list and the selected torrent's details; the status bar runs along the
-- bottom of every page. Every mod reads `app.torrent`
-- (crates/moonframe-torrent) and sends its choices to `provider:torrent`,
-- which keeps them, so they stay in step.

local activity_bar = use "activity-bar"

local riptide_palette = use "riptide-palette"

local PROVIDER = "provider:torrent"

-- Every action, declared once: the menus are made from this list, and the
-- command palette (⌘K) and Help > Keyboard Shortcuts (⌘/) list the items
-- with an id (components/riptide-palette). A menu sends as a click from
-- the shell does; a pick in the palette asks first (see `ask`).
local ACTIONS: { { title: string, items: { any } } } = {
	{ title = "File", items = {
		{ id = "open-add", icon = "plus", label = "Add Torrents…", msg = "open-add", to = "toolbar", shortcut = "secondary-o" },
		{ id = "open-create", icon = "square-pen", label = "Create a Torrent…", msg = "open-create", to = "toolbar", shortcut = "secondary-n" },
		"-",
		{ id = "import", icon = "download", label = "Import from qBittorrent…", msg = "import", to = "toolbar" },
		{ id = "settings", icon = "settings", label = "Settings…", msg = "settings", to = "toolbar", shortcut = "secondary-," },
	} },
	{ title = "Torrent", items = {
		{ id = "start", icon = "play", label = "Start", msg = { start = true }, to = PROVIDER, shortcut = "secondary-shift-s" },
		{ id = "stop", icon = "pause", label = "Stop", msg = { stop = true }, to = PROVIDER, shortcut = "secondary-." },
		"-",
		{ id = "reannounce", icon = "refresh-cw", label = "Announce Again", msg = { reannounce = true }, to = PROVIDER, shortcut = "secondary-shift-a" },
		{ id = "recheck", icon = "list-checks", label = "Check Files Again", msg = { recheck = true }, to = PROVIDER, shortcut = "secondary-shift-c" },
		"-",
		{ id = "pause-all", icon = "circle-pause", label = "Pause Everything", msg = { pause_all = true }, to = PROVIDER, shortcut = "secondary-alt-.", once = true },
		{ id = "resume-all", icon = "circle-play", label = "Resume What Ran", msg = { resume_all = true }, to = PROVIDER, shortcut = "secondary-alt-r", once = true },
		"-",
		{ id = "select-all", icon = "list-checks", label = "Select All Torrents", msg = { check_all = true }, to = PROVIDER, shortcut = "secondary-alt-a" },
		{ id = "select-none", icon = "list-x", label = "Select None", msg = { check_all = false }, to = PROVIDER, shortcut = "secondary-alt-shift-a" },
		{ id = "find", icon = "search", label = "Find", msg = "find", to = "toolbar", shortcut = "secondary-f" },
		"-",
		{ id = "remove", icon = "trash-2", label = "Remove…", msg = "remove", to = "toolbar", shortcut = "secondary-backspace" },
	} },
	{ title = "View", items = {
		{ id = "page-torrents", icon = "layers", label = "Torrents", msg = { activity = "torrents" }, shortcut = "secondary-1" },
		{ id = "page-trackers", icon = "network", label = "Trackers", msg = { activity = "trackers" }, shortcut = "secondary-2" },
		{ id = "page-rss", icon = "inbox", label = "RSS", msg = { activity = "rss" }, shortcut = "secondary-3" },
		{ id = "page-search", icon = "search", label = "Search", msg = { activity = "search" } },
		{ id = "page-library", icon = "hard-drive", label = "Library", msg = { activity = "library" }, shortcut = "secondary-4" },
		{ id = "page-automation", icon = "workflow", label = "Automation", msg = { activity = "automation" }, shortcut = "secondary-5" },
		{ id = "page-servers", icon = "server", label = "Servers", msg = { activity = "servers" }, shortcut = "secondary-6" },
		{ id = "page-log", icon = "scroll-text", label = "Log", msg = { activity = "log" } },
		{ id = "page-fixes", icon = "wrench", label = "What to Fix", msg = { activity = "fixes" }, shortcut = "secondary-7" },
		{ id = "page-statistics", icon = "chart-line", label = "Statistics", msg = { activity = "statistics" }, shortcut = "secondary-8" },
		"-",
		{ id = "toggle-left", icon = "panel-left", label = "Show or Hide the Filters", msg = "toggle-left", shortcut = "secondary-s" },
		{ id = "toggle-bottom", icon = "panel-bottom", label = "Show or Hide the Details", msg = "toggle-bottom", shortcut = "secondary-i" },
		{ id = "list-options", icon = "columns-3", label = "Columns and Grouping…", msg = "list-options", to = "torrents" },
		{ id = "tab-general", icon = "info", label = "General Tab", msg = { tab = "general" }, to = PROVIDER, shortcut = "secondary-alt-1" },
		{ id = "tab-trackers", icon = "network", label = "Trackers Tab", msg = { tab = "trackers" }, to = PROVIDER, shortcut = "secondary-alt-2" },
		{ id = "tab-peers", icon = "users", label = "Peers Tab", msg = { tab = "peers" }, to = PROVIDER, shortcut = "secondary-alt-3" },
		{ id = "tab-files", icon = "folder", label = "Files Tab", msg = { tab = "files" }, to = PROVIDER, shortcut = "secondary-alt-4" },
		"-",
		{ id = "palette", icon = "command", label = "Command Palette…", msg = "palette", shortcut = "secondary-k" },
		"-",
		{ id = "vpn", icon = "shield", label = "VPN & Privacy…", msg = "vpn-open", to = "statusbar" },
		{ id = "leak-check", icon = "shield-check", label = "Run the Leak Check", msg = { leak_check = true }, to = PROVIDER },
		"-",
		{ id = "reconnect", icon = "rotate-ccw", label = "Reconnect to qBittorrent", msg = { reconnect = true }, to = PROVIDER, shortcut = "secondary-r" },
	} },
	{ title = "Window", items = {
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
	{ title = "Help", items = {
		{ id = "shortcuts", icon = "keyboard", label = "Keyboard Shortcuts", msg = "shortcuts", shortcut = "secondary-/" },
	} },
}

-- What the provider takes from any mod (crates/moonframe-torrent gate.rs):
-- the palette sends these at once. Anything else a pick sends to the
-- provider changes torrents, so it asks, and its button sends.
local OPEN = { check_all = true, filter = true, focus = true, reconnect = true, tab = true }

-- The menus, as the host takes them, and the palette's actions by id.
local MENUS: { { title: string, items: { any } } } = {}
local PALETTE: { any } = {}
local BY_ID: { [string]: any } = {}
for _, menu in ACTIONS do
	local items = {}
	for _, item in menu.items do
		if type(item) ~= "table" then
			table.insert(items, item)
			continue
		end
		table.insert(items, { label = item.label, msg = item.msg, to = item.to, shortcut = item.shortcut, command = item.command, once = item.once })
		if item.id then
			local action = { id = item.id, label = item.label, icon = item.icon, group = menu.title, shortcut = item.shortcut, msg = item.msg, to = item.to }
			table.insert(PALETTE, action)
			BY_ID[item.id] = action
		end
	end
	table.insert(MENUS, { title = menu.title, items = items })
end

-- Whether a pick of `action` must ask before it acts.
local function ask(action: any): boolean
	if action.to ~= PROVIDER or type(action.msg) ~= "table" then
		return false
	end
	for key in action.msg do
		if not OPEN[key] then
			return true
		end
	end
	return false
end

local PAGES = {
	{ id = "torrents", icon = "layers", tooltip = "Torrents" },
	{ id = "trackers", icon = "network", tooltip = "Trackers" },
	{ id = "rss", icon = "inbox", tooltip = "RSS" },
	{ id = "search", icon = "search", tooltip = "Search" },
	{ id = "library", icon = "hard-drive", tooltip = "Library" },
	{ id = "automation", icon = "workflow", tooltip = "Automation" },
	{ id = "servers", icon = "server", tooltip = "Servers" },
	{ id = "log", icon = "scroll-text", tooltip = "Log" },
	{ id = "fixes", icon = "wrench", tooltip = "What to fix" },
	{ id = "statistics", icon = "chart-line", tooltip = "Statistics" },
}

-- The pages, with `count` on the one named `id`.
local function with_count(pages: { any }, id: string, count: number?): { any }
	local out = {}
	for _, item in pages do
		if item.id == id then
			item = table.clone(item)
			item.count = count
		end
		table.insert(out, item)
	end
	return out
end

type State = {
	left: boolean,
	bottom: boolean,
	page: string,
	-- The command palette and the shortcuts sheet are open.
	palette: boolean,
	keys: boolean,
	-- The torrent action picked in the palette, asking.
	confirm: string?,
	-- The provider's last `acted.seq` seen: a new one of the asked action's
	-- kind says it ran, which closes the question (a failure leaves it
	-- open, its notice saying why).
	acted: number?,
}

-- What a pick of the palette's `id` sends: a filter, a torrent, or an
-- action (asking first when it changes torrents).
local function pick(state: State, id: string): { any }?
	local kind, filter = string.match(id, "^filter:(%a+):(.*)$")
	if kind then
		state.page = "torrents"
		return { { to = PROVIDER, msg = { filter = { kind = kind, id = filter } } }, { to = PROVIDER, msg = { page = "torrents" } } }
	end
	local hash = string.match(id, "^torrent:(.+)$")
	if hash then
		state.page = "torrents"
		return { { to = PROVIDER, msg = { focus = hash } } }
	end
	local action = BY_ID[id]
	if not action then
		return nil
	end
	if ask(action) then
		state.confirm = id
		return nil
	end
	if action.to then
		return { { to = action.to, msg = action.msg } }
	end
	return nil
end

local function update(state: State, msg: any): (State, { any }?)
	if msg == "toggle-left" then
		state.left = not state.left
	elseif msg == "toggle-bottom" then
		state.bottom = not state.bottom
	elseif msg == "palette" then
		state.palette = not state.palette
		state.keys = false
	elseif msg == "shortcuts" then
		state.keys = not state.keys
		state.palette = false
	elseif msg == "palette-close" then
		state.palette = false
	elseif msg == "keys-close" then
		state.keys = false
	elseif msg == "confirm-close" then
		state.confirm = nil
	elseif type(msg) == "table" and msg.topic == "provider/torrent" then
		local acted = msg.value and msg.value.acted
		if acted and acted.seq ~= state.acted then
			local asked = state.acted ~= nil and state.confirm and BY_ID[state.confirm]
			if asked and type(asked.msg) == "table" and asked.msg[acted.kind] ~= nil then
				state.confirm = nil
			end
			state.acted = acted.seq
		end
	elseif type(msg) == "table" and type(msg.run) == "string" then
		state.palette = false
		if msg.run == "palette" then
			return state, nil
		end
		local action = BY_ID[msg.run]
		if action and not action.to then
			return update(state, action.msg)
		end
		return state, pick(state, msg.run)
	elseif type(msg) == "table" and msg.activity then
		state.page = msg.activity
		-- The provider reads RSS and the trackers' figures only for
		-- their page.
		return state, { { to = PROVIDER, msg = { page = state.page } } }
	end
	return state, nil
end

return mod<<State>> {
	window = { size = { width = 1440, height = 860 } },

	about = {
		version = "0.1",
		description = "A BitTorrent client for private-tracker seeding, bound to a VPN. Runs with qBittorrent or the built-in libtorrent engine.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = MENUS,

	-- Only to see `acted`, which says an asked action ran.
	subscribe = { "provider/torrent" },

	init = function(previous)
		local state = previous or { left = true, bottom = true, page = "torrents" } :: any
		state.page = state.page or "torrents"
		state.palette, state.keys, state.confirm = false, false, nil
		return state
	end,

	update = update,

	view = function(state, app)
		-- After a relaunch the provider starts on Torrents: tell it again.
		local torrent = app.torrent
		local page = state.page
		if torrent and torrent.choice and torrent.choice.page ~= page then
			page = torrent.choice.page
		end
		local body
		if page == "torrents" then
			body = ui.hsplit {
				id = "body",
				ui.pane { size = 240, min = 180, max = 400, fixed = true, visible = state.left, surface = "sidebar", ui.region "left" },
				ui.pane {
					ui.vsplit {
						id = "main",
						ui.pane { min = 160, ui.region "main" },
						ui.pane { size = 280, min = 140, max = 600, fixed = true, visible = state.bottom, ui.region "bottom" },
					},
				},
			}
		else
			body = ui.column { grow = true, gap = "none", ui.region(page) }
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row { shrink = false, gap = "none", ui.region "top" },
			ui.divider(),
			ui.row {
				grow = true,
				gap = "none",
				activity_bar { items = with_count(PAGES, "fixes", torrent and torrent.fixes and torrent.fixes.count), selected = page },
				body,
			},
			ui.row { shrink = false, gap = "none", ui.region "status" },
			riptide_palette {
				actions = PALETTE,
				palette = state.palette,
				keys = state.keys,
				confirm = state.confirm and BY_ID[state.confirm],
				torrent = torrent,
			},
		}
	end,
}
