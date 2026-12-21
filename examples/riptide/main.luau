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
	{ title = "Torrent", items = {
		{ label = "Start", msg = { start = true }, to = "provider:torrent" },
		{ label = "Stop", msg = { stop = true }, to = "provider:torrent" },
		"-",
		{ label = "Announce Again", msg = { reannounce = true }, to = "provider:torrent" },
		{ label = "Check Files Again", msg = { recheck = true }, to = "provider:torrent" },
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
		{ label = "What to Fix", msg = { activity = "fixes" }, shortcut = "secondary-7" },
		"-",
		{ label = "Show or Hide the Filters", msg = "toggle-left", shortcut = "secondary-s" },
		{ label = "Show or Hide the Details", msg = "toggle-bottom", shortcut = "secondary-i" },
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
}

local PAGES = {
	{ id = "torrents", icon = "layers", tooltip = "Torrents" },
	{ id = "trackers", icon = "network", tooltip = "Trackers" },
	{ id = "rss", icon = "inbox", tooltip = "RSS" },
	{ id = "library", icon = "hard-drive", tooltip = "Library" },
	{ id = "automation", icon = "workflow", tooltip = "Automation" },
	{ id = "servers", icon = "server", tooltip = "Servers" },
	{ id = "fixes", icon = "wrench", tooltip = "What to fix" },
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
				activity_bar { items = with_count(PAGES, "fixes", torrent and torrent.fixes and torrent.fixes.count), selected = page },
				body,
			},
			ui.row { shrink = false, gap = "none", ui.region "status" },
		}
	end,
}
