-- Riptide's shell: a strip of pages on the left (Torrents, Trackers, RSS, Library),
-- the toolbar across the top, and the page. Torrents holds the filters, the
-- list and the selected torrent's details; the status bar runs along the
-- bottom of every page. Every mod reads `app.torrent`
-- (crates/moonframe-torrent) and sends its choices to `provider:torrent`,
-- which keeps them, so they stay in step.

local activity_bar = use "activity-bar"

local MENUS: { { title: string, items: { any } } } = {
	{ title = "File", items = {
		{ label = "Add Torrents…", msg = "open-add", to = "toolbar", shortcut = "secondary-o" },
		{ label = "Create a Torrent…", msg = "open-create", to = "toolbar", shortcut = "secondary-n" },
		"-",
		{ label = "Import from qBittorrent…", msg = "import", to = "toolbar" },
		{ label = "Settings…", msg = "settings", to = "toolbar", shortcut = "secondary-," },
	} },
	-- Keys: mods/palette lists the same ones, in Help > Keyboard Shortcuts.
	{ title = "Torrent", items = {
		{ label = "Start", msg = { start = true }, to = "provider:torrent", shortcut = "secondary-shift-s" },
		{ label = "Stop", msg = { stop = true }, to = "provider:torrent", shortcut = "secondary-." },
		"-",
		{ label = "Announce Again", msg = { reannounce = true }, to = "provider:torrent", shortcut = "secondary-shift-a" },
		{ label = "Check Files Again", msg = { recheck = true }, to = "provider:torrent", shortcut = "secondary-shift-c" },
		"-",
		{ label = "Pause Everything", msg = { pause_all = true }, to = "provider:torrent", shortcut = "secondary-alt-.", once = true },
		{ label = "Resume What Ran", msg = { resume_all = true }, to = "provider:torrent", shortcut = "secondary-alt-r", once = true },
		"-",
		{ label = "Select All Torrents", msg = { check_all = true }, to = "provider:torrent", shortcut = "secondary-alt-a" },
		{ label = "Select None", msg = { check_all = false }, to = "provider:torrent", shortcut = "secondary-alt-shift-a" },
		{ label = "Find", msg = "find", to = "toolbar", shortcut = "secondary-f" },
		"-",
		{ label = "Remove…", msg = "remove", to = "toolbar", shortcut = "secondary-backspace" },
	} },
	{ title = "View", items = {
		{ label = "Torrents", msg = { activity = "torrents" }, shortcut = "secondary-1" },
		{ label = "Trackers", msg = { activity = "trackers" }, shortcut = "secondary-2" },
		{ label = "RSS", msg = { activity = "rss" }, shortcut = "secondary-3" },
		{ label = "Library", msg = { activity = "library" }, shortcut = "secondary-4" },
		{ label = "Automation", msg = { activity = "automation" }, shortcut = "secondary-5" },
		{ label = "Servers", msg = { activity = "servers" }, shortcut = "secondary-6" },
		"-",
		{ label = "Show or Hide the Filters", msg = "toggle-left", shortcut = "secondary-s" },
		{ label = "Show or Hide the Details", msg = "toggle-bottom", shortcut = "secondary-i" },
		{ label = "General", msg = { tab = "general" }, to = "provider:torrent", shortcut = "secondary-alt-1" },
		{ label = "Trackers", msg = { tab = "trackers" }, to = "provider:torrent", shortcut = "secondary-alt-2" },
		{ label = "Peers", msg = { tab = "peers" }, to = "provider:torrent", shortcut = "secondary-alt-3" },
		{ label = "Files", msg = { tab = "files" }, to = "provider:torrent", shortcut = "secondary-alt-4" },
		"-",
		{ label = "Command Palette…", msg = "open", to = "palette", shortcut = "secondary-k" },
		"-",
		{ label = "VPN & Privacy…", msg = "vpn-open", to = "statusbar" },
		{ label = "Run the Leak Check", msg = { leak_check = true }, to = "provider:torrent" },
		"-",
		{ label = "Reconnect to qBittorrent", msg = { reconnect = true }, to = "provider:torrent", shortcut = "secondary-r" },
	} },
	{ title = "Window", items = {
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
	{ title = "Help", items = {
		{ label = "Keyboard Shortcuts", msg = "shortcuts", to = "palette", shortcut = "secondary-/" },
	} },
}

local PAGES = {
	{ id = "torrents", icon = "layers", tooltip = "Torrents" },
	{ id = "trackers", icon = "network", tooltip = "Trackers" },
	{ id = "rss", icon = "inbox", tooltip = "RSS" },
	{ id = "library", icon = "hard-drive", tooltip = "Library" },
	{ id = "automation", icon = "workflow", tooltip = "Automation" },
	{ id = "servers", icon = "server", tooltip = "Servers" },
}

type State = {
	left: boolean,
	bottom: boolean,
	page: string,
}

return mod<<State>> {
	window = { size = { width = 1440, height = 860 } },

	about = {
		version = "0.1",
		description = "A BitTorrent client for private-tracker seeding, bound to a VPN. Runs with qBittorrent or the built-in libtorrent engine.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = MENUS,

	init = function(previous)
		local state = previous or { left = true, bottom = true, page = "torrents" } :: any
		state.page = state.page or "torrents"
		return state
	end,

	update = function(state, msg)
		if msg == "toggle-left" then
			state.left = not state.left
		elseif msg == "toggle-bottom" then
			state.bottom = not state.bottom
		elseif type(msg) == "table" and msg.activity then
			state.page = msg.activity
			-- The provider reads RSS and the trackers' figures only for
			-- their page.
			return state, { { to = "provider:torrent", msg = { page = state.page } } }
		end
		return state
	end,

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
				activity_bar { items = PAGES, selected = page },
				body,
			},
			ui.row { shrink = false, gap = "none", ui.region "status" },
		}
	end,
}
