-- The torrents: one row each, sortable by any column. A click selects one
-- (its details show below); the torrent provider keeps the sort and the
-- selection. Until qBittorrent answers, it says why and offers to retry.
-- .torrent files dropped on it open the toolbar's Add dialog. A red strip
-- across the top says so while the VPN guard holds the torrents.

local context_menu = use "context-menu"
local banner = use "banner"
local empty_state = use "empty-state"
local error_state = use "error-state"
local loading = use "loading"
local pill = use "pill"
local progress = use "progress"
local table_view = use "table"

local COLUMNS = {
	{ key = "queue", title = "#", width = 36, align = "right", mono = true, muted = true },
	{ key = "name", title = "Name" },
	{ key = "size", title = "Size", width = 76, align = "right", mono = true },
	{ key = "progress", title = "Progress", width = 104 },
	{ key = "status", title = "Status", width = 124 },
	{ key = "tracker", title = "Tracker", width = 128, muted = true },
	{ key = "seeds", title = "Seeds", width = 76, align = "right", mono = true },
	{ key = "peers", title = "Peers", width = 76, align = "right", mono = true },
	{ key = "down", title = "Down", width = 84, align = "right", mono = true },
	{ key = "up", title = "Up", width = 84, align = "right", mono = true },
	{ key = "ratio", title = "Ratio", width = 56, align = "right", mono = true },
	{ key = "eta", title = "ETA", width = 56, align = "right", muted = true },
}

-- The strip shown while the guard holds or warns, by its state.
local GUARD = {
	blocked = "VPN unavailable. The guard is requesting a stop and blocking new starts.",
	binding = "Waiting for the engine to confirm its VPN binding.",
	leak = "Trackers saw this computer's own address, so every torrent is stopped. Check the VPN, then run the leak check again.",
	exposed = "The VPN is down and the kill switch is off: torrents are still trying.",
}

local BAR = { success = "success", danger = "danger", muted = "muted", warning = "warning" }

local function cells(row: any, menu: string?, index: number): any
	local name = ui.row {
		context = { menu = row.id, index = index },
		gap = "small",
		align = "center",
		ui.icon { row.icon, tone = row.tone },
		ui.text { row.name, truncate = true },
		if row.hit_and_run then ui.icon { "clock", tone = "warning", tooltip = "Seeding requirement outstanding. Review Trackers before stopping or removing." }
		elseif row.private then ui.icon { "lock", tone = "muted", tooltip = "Private torrent" } else nil,
	}
	return {
		id = row.id,
		checked = row.checked,
		queue = row.queue,
		name = if menu == row.id then context_menu {
			open = true, dismiss = "dismiss", context = "dismiss",
			items = {
				{ id = "manage", label = "Manage torrent…", icon = "settings" },
				{ id = "category", label = "Change category…", icon = "folder" },
				{ id = "tags", label = "Edit tags…", icon = "tag" },
				{ id = "move", label = "Move storage…", icon = "folder-open" },
				{ id = "queue", label = "Move in queue…", icon = "list-ordered" },
				"separator",
				{ id = "remove", label = "Remove…", icon = "trash-2", danger = true },
			},
			name,
		} else name,
		size = row.size,
		progress = progress { value = row.progress, detail = row.percent, width = 90, height = 4, tone = BAR[row.tone] or "accent" },
		status = pill { label = row.status, tone = row.tone == "muted" and "neutral" or row.tone },
		tracker = row.tracker,
		seeds = row.seeds,
		peers = row.peers,
		down = row.down,
		up = row.up,
		ratio = row.ratio,
		eta = row.eta,
	}
end

return mod {
	region = "main",
	title = "Torrents",

	init = function()
		return { menu = nil } :: any
	end,

	update = function(state, msg)
		if msg == "dismiss" then
			state.menu = nil
		elseif type(msg) == "table" and msg.menu then
			state.menu = msg.menu
			state.index = msg.index
		elseif type(msg) == "table" and msg.pick and state.menu then
			local id = state.menu
			state.menu = nil
			return state, { { to = "toolbar", msg = { panel = msg.pick, hashes = { id }, index = state.index } } }
		elseif type(msg) == "table" and msg.paths then
			return state, { { to = "toolbar", msg = { files = msg.paths } } }
		end
		return state
	end,

	view = function(state, app)
		local torrent = app.torrent
		if not torrent then
			return loading { block = true, text = "Starting…" }
		end
		local engine = torrent.engine
		if not engine.connected then
			if engine.error then
				return error_state {
					block = true,
					title = "Can't reach qBittorrent",
					message = `Check the Web UI at {engine.url}, or open Settings to change the connection.`,
					details = engine.error,
					retry = { reconnect = true },
					to = "provider:torrent",
				}
			end
			return loading { block = true, text = "Connecting to qBittorrent…", detail = engine.url }
		end
		if torrent.total == 0 then
			-- Still a drop target: the first torrent can be dropped here.
			return ui.column {
				grow = true,
				gap = "none",
				drop = "dropped",
				empty_state {
					icon = "inbox",
					title = "No torrents yet",
					message = "Drop .torrent files here, or choose Add.",
				},
			}
		end
		local choice = torrent.choice
		local vpn = torrent.vpn
		local warning: string? = if vpn then GUARD[vpn.state] else nil
		return ui.column {
			grow = true,
			gap = "none",
			drop = "dropped",
			warning and banner {
				text = warning :: string,
				icon = "shield",
				tone = "danger",
				solid = true,
				action = { label = "VPN settings", msg = "vpn-open", to = "statusbar" },
			} or nil,
			table_view {
				grow = true,
				zebra = true,
				columns = COLUMNS,
				count = #torrent.rows,
				row = function(index: number)
					return cells(torrent.rows[index], state.menu, index)
				end,
				checkable = true,
				checked_count = #torrent.checked,
				check_all = { check_all = #torrent.checked ~= #torrent.rows },
				scroll_to = { row = 1, seq = { choice.query, choice.filter.kind, choice.filter.id } },
				selected = choice.selected,
				sort = choice.sort,
				descending = choice.descending,
				empty = "No torrent matches this filter",
				to = "provider:torrent",
			},
		}
	end,
}
