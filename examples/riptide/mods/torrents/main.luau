-- The torrents: one row each, sortable by any column. A click selects one
-- (its details show below); the torrent provider keeps the sort and the
-- selection. Until qBittorrent answers, it says why and offers to retry.
-- .torrent files dropped on it open the toolbar's Add dialog. A red strip
-- across the top says so while the VPN guard holds the torrents.
-- Shift-click a header to sort by it second. Rows group under headings
-- (View > Columns and Grouping…), whose box checks the whole group. A
-- right-click opens every action that applies, and Copy; a row dragged onto
-- a category or tag in the filters sets it. The provider keeps the layout,
-- per server.

local context_menu = use "context-menu"
local banner = use "banner"
local empty_state = use "empty-state"
local error_state = use "error-state"
local loading = use "loading"
local pill = use "pill"
local progress = use "progress"
local list_options = use "riptide-list-options"
local table_view = use "table"

local PROVIDER = "provider:torrent"

-- Every column a row can show; `app.torrent.list.columns` picks and orders.
local COLUMNS: { [string]: any } = {
	name = { title = "Name" },
	size = { title = "Size", width = 76, align = "right", mono = true },
	progress = { title = "Progress", width = 104 },
	status = { title = "Status", width = 124 },
	tracker = { title = "Tracker", width = 128, muted = true },
	seeds = { title = "Seeds", width = 76, align = "right", mono = true },
	peers = { title = "Peers", width = 76, align = "right", mono = true },
	down = { title = "Down", width = 84, align = "right", mono = true },
	up = { title = "Up", width = 84, align = "right", mono = true },
	ratio = { title = "Ratio", width = 56, align = "right", mono = true },
	eta = { title = "ETA", width = 56, align = "right", muted = true },
	added = { title = "Added", width = 124, muted = true, mono = true },
	completed = { title = "Completed", width = 124, muted = true, mono = true },
	seeded = { title = "Seeding time", width = 96, align = "right", muted = true },
	category = { title = "Category", width = 110 },
	tags = { title = "Tags", width = 120, muted = true },
	save_path = { title = "Save path", width = 180, muted = true },
	queue = { title = "Queue", width = 56, align = "right", mono = true },
	availability = { title = "Availability", width = 84, align = "right", mono = true },
	ratio_limit = { title = "Ratio limit", width = 80, align = "right", mono = true },
	uploaded = { title = "Uploaded", width = 84, align = "right", mono = true },
	downloaded = { title = "Downloaded", width = 92, align = "right", mono = true },
}

local TITLES: { [string]: string } = {}
for key, column in COLUMNS do
	TITLES[key] = column.title
end

-- Past this many pixels of fixed columns, the name keeps a width of its
-- own rather than shrinking to nothing; the last columns clip instead.
local CROWDED = 760

local function columns(keys: { string }): { any }
	local out = {}
	local fixed = 0
	for _, key in keys do
		local column = COLUMNS[key]
		if column then
			local copy = table.clone(column)
			copy.key = key
			fixed += column.width or 0
			table.insert(out, copy)
		end
	end
	if fixed > CROWDED and out[1] and out[1].key == "name" then
		out[1].width = 240
	end
	return out
end

-- The strip shown while the guard holds or warns, by its state.
local GUARD = {
	blocked = "VPN unavailable. The guard is requesting a stop and blocking new starts.",
	binding = "Waiting for the engine to confirm its VPN binding.",
	leak = "Trackers saw this computer's own address, so every torrent is stopped. Check the VPN, then run the leak check again.",
	exposed = "The VPN is down and the kill switch is off: torrents are still trying.",
}

local BAR = { success = "success", danger = "danger", muted = "muted", warning = "warning" }

-- A right-click's actions, on the checked torrents when the row is one
-- of them, else on the row alone. Copy and the folder are the row's own.
local function menu_items(torrent: any, row: any, index: number): { any }
	local selection = torrent.selection
	local hashes = if row.checked and selection and selection.count > 1 then selection.hashes else { row.id }
	local several = row.checked and selection and selection.count > 1
	-- Through this mod's update, which opens the toolbar's dialog and
	-- closes the menu: a dialog, not an action.
	local function panel(kind: string)
		return { pick = kind, hashes = hashes, index = index }
	end
	local items: { any } = {
		{ id = "start", label = "Start", icon = "play", msg = { start = hashes }, to = PROVIDER },
		{ id = "stop", label = "Stop", icon = "pause", msg = { stop = hashes }, to = PROVIDER },
		{ id = "reannounce", label = "Announce again", icon = "refresh-cw", msg = { reannounce = hashes }, to = PROVIDER },
		{ id = "recheck", label = "Check files again", icon = "list-checks", msg = { recheck = hashes }, to = PROVIDER },
		"separator",
		{ id = "manage", label = if several then `Manage {selection.count} torrents…` else "Manage torrent…", icon = "settings", msg = panel("manage"), to = "torrents" },
		{ id = "category", label = "Change category…", icon = "folder", msg = panel("category"), to = "torrents" },
		{ id = "tags", label = "Edit tags…", icon = "tag", msg = panel("tags"), to = "torrents" },
		{ id = "move", label = "Move storage…", icon = "folder-open", msg = panel("move"), to = "torrents" },
		{ id = "queue", label = "Move in queue…", icon = "list-ordered", msg = panel("queue"), to = "torrents" },
	}
	local info = torrent.menu
	if info and info.id == row.id then
		table.insert(items, "separator")
		local copies: { any } = {}
		local function copy(id: string, label: string, text: string?)
			if text and text ~= "" then
				table.insert(copies, { id = id, label = label, icon = "copy", copy = text, msg = { menu = false }, to = PROVIDER })
			end
		end
		copy("copy-name", "Name", info.name)
		copy("copy-v1", "Info hash v1", info.hash_v1)
		copy("copy-v2", "Info hash v2", info.hash_v2)
		copy("copy-magnet", "Magnet link", info.magnet)
		copy("copy-comment", "Comment", info.comment)
		copy("copy-path", "Content path", info.content_path)
		-- Named after the row, so another row's menu opens folded.
		table.insert(items, { id = `copy:{row.id}`, label = "Copy", icon = "copy", items = copies })
		if info["local"] then
			table.insert(items, "separator")
			table.insert(items, { id = "reveal", label = "Open destination folder", icon = "folder-open", msg = { manage = { kind = "reveal", hashes = { row.id } } }, to = PROVIDER })
		end
	end
	table.insert(items, "separator")
	table.insert(items, { id = "check-all", label = "Select all", icon = "list-checks", msg = { check_all = true, menu = false }, to = PROVIDER })
	table.insert(items, { id = "invert", label = "Invert selection", icon = "arrow-left-right", msg = { check_invert = true, menu = false }, to = PROVIDER })
	table.insert(items, "separator")
	table.insert(items, { id = "remove", label = "Remove…", icon = "trash-2", danger = true, msg = panel("remove"), to = "torrents" })
	return items
end

-- A group's heading, across the row: fold, title, count and size.
local function heading(row: any): any
	return {
		id = row.id,
		checked = row.checked,
		msg = { fold = row.id },
		name = ui.row {
			gap = "small",
			align = "center",
			ui.icon { (if row.collapsed then "chevron-right" else "chevron-down") :: any, size = "small", tone = "muted" },
			ui.text { row.name, weight = "semibold", size = "small", truncate = true },
			ui.text { tostring(row.count), tone = "muted", size = "small" },
		},
		-- The group's total under Size, so the title keeps the room.
		size = row.size,
	}
end

local function cells(torrent: any, row: any, index: number, menu: string?, keys: { string }, expanded: string?): any
	if row.group then
		return heading(row)
	end
	local open = menu ~= nil and menu == row.id
	local name = ui.row {
		context = { menu = row.id },
		to = PROVIDER,
		carry = { hash = row.id },
		carry_label = row.name,
		gap = "small",
		align = "center",
		ui.icon { row.icon :: any, tone = row.tone :: any },
		ui.text { row.name, truncate = true },
		if row.hit_and_run then ui.icon { "clock", tone = "warning", tooltip = "Seeding requirement outstanding. Review Trackers before stopping or removing." }
		elseif row.private then ui.icon { "lock", tone = "muted", tooltip = "Private torrent" } else nil,
	}
	local out: { [string]: any } = {
		id = row.id,
		checked = row.checked,
		name = if open then context_menu {
			-- Its own messages (the Copy submenu, closing) come here; each
			-- item says where its own goes.
			open = true, dismiss = "menu-close", context = { menu = row.id },
			expanded = expanded,
			width = 240,
			items = menu_items(torrent, row, index),
			name,
		} else name,
	}
	-- Only the shown columns: each field is read from the provider's list.
	for _, key in keys do
		if key == "name" then
			continue
		elseif key == "progress" then
			out.progress = progress { value = row.progress, detail = row.percent, width = 90, height = 4, tone = BAR[row.tone] or "accent" }
		elseif key == "status" then
			out.status = pill { label = row.status, tone = row.tone == "muted" and "neutral" or row.tone }
		elseif key == "tags" then
			local tags = row.tags
			out.tags = if type(tags) == "table" then table.concat(tags, ", ") else tags
		else
			out[key] = row[key]
		end
	end
	return out
end

return mod {
	region = "main",
	title = "Torrents",

	init = function()
		return { options = false } :: any
	end,

	update = function(state, msg)
		if msg == "list-options" then
			state.options = true
		elseif msg == "close-options" then
			state.options = false
		elseif msg == "menu-close" then
			state.expanded = nil
			return state, { { to = PROVIDER, msg = { menu = false } } }
		elseif type(msg) == "table" and msg.expand then
			state.expanded = if state.expanded == msg.expand then nil else msg.expand
		elseif type(msg) == "table" and msg.menu then
			-- A right-click on the open menu's row.
			state.expanded = nil
			return state, { { to = PROVIDER, msg = { menu = msg.menu } } }
		elseif type(msg) == "table" and msg.pick then
			state.expanded = nil
			return state, {
				{ to = "toolbar", msg = { panel = msg.pick, hashes = msg.hashes, index = msg.index } },
				{ to = PROVIDER, msg = { menu = false } },
			}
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
		local list = torrent.list
		-- Read once: each row asks.
		local menu = list.menu
		local keys = list.columns
		local rows = torrent.rows
		local shown = torrent.shown or #rows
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
				columns = columns(keys),
				count = #torrent.rows,
				row = function(index: number)
					return cells(torrent, rows[index], index, menu, keys, state.expanded)
				end,
				checkable = true,
				-- Headings are rows too: the header's box counts torrents.
				checked_count = if shown > 0 and #torrent.checked >= shown
					then #torrent.rows
					else math.min(#torrent.checked, math.max(#torrent.rows - 1, 0)),
				check_all = { check_all = #torrent.checked ~= shown },
				scroll_to = { row = 1, seq = { choice.query, choice.filter.kind, choice.filter.id } },
				selected = choice.selected,
				sort = choice.sort,
				descending = choice.descending,
				then_sort = list.then_sort,
				then_descending = list.then_descending,
				held = true,
				empty = "No torrent matches this filter",
				to = PROVIDER,
			},
			-- Built only while open: the list redraws on every tick.
			state.options and list_options {
				open = true,
				dismiss = "close-options",
				list = list,
				titles = TITLES,
			} or nil,
		}
	end,
}
