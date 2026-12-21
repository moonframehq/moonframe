-- The selected torrent's details, under the list: General, Trackers (their
-- passkeys hidden), Peers, Files and Options (riptide-options: limits,
-- share limits, download order, queue). The torrent provider fetches only
-- the open tab's list, every two seconds while it shows. What is typed in
-- Options is kept here until saved, per torrent.

local checkbox = use "checkbox"
local empty_state = use "empty-state"
local key_values = use "key-values"
local loading = use "loading"
local pill = use "pill"
local progress = use "progress"
local riptide_options = use "riptide-options"
local table_view = use "table"
local tabs = use "tabs"

local TABS = {
	{ closable = false, id = "general", label = "General", icon = "info" },
	{ closable = false, id = "trackers", label = "Trackers", icon = "network" },
	{ closable = false, id = "peers", label = "Peers", icon = "users" },
	{ closable = false, id = "files", label = "Files", icon = "folder" },
	{ closable = false, id = "options", label = "Options", icon = "sliders-horizontal" },
}

-- A click on a file's priority steps to the next: qBittorrent's numbers.
local NEXT_PRIORITY = { Normal = 6, High = 7, Maximum = 0, Skip = 1 }

local function trackers(list: { any })
	local rows: { any } = {}
	for _, tracker in list do
		table.insert(rows, {
			id = tracker.id,
			url = tracker.url,
			status = pill { label = tracker.status, tone = tracker.tone },
			seeds = tracker.seeds,
			leeches = tracker.leeches,
			downloaded = tracker.downloaded,
			next = tracker.next,
			message = tracker.message,
		})
	end
	return table_view {
		id = "riptide-trackers",
		grow = true,
		sortable = false,
		columns = {
			{ key = "url", title = "Tracker", mono = true },
			{ key = "status", title = "Status", width = 120 },
			{ key = "seeds", title = "Seeds", width = 64, align = "right", mono = true },
			{ key = "leeches", title = "Leeches", width = 72, align = "right", mono = true },
			{ key = "downloaded", title = "Snatched", width = 80, align = "right", mono = true },
			{ key = "next", title = "Next", width = 72, align = "right", muted = true },
			{ key = "message", title = "Message", muted = true },
		},
		rows = rows,
		empty = "No trackers",
	}
end

local function peers(list: { any })
	local rows: { any } = {}
	for _, peer in list do
		table.insert(rows, {
			id = peer.id,
			address = peer.address,
			client = peer.client,
			flags = peer.flags,
			progress = progress { value = peer.progress, detail = peer.percent, width = 80, height = 4 },
			down = peer.down,
			up = peer.up,
		})
	end
	return table_view {
		id = "riptide-peers",
		grow = true,
		sortable = false,
		columns = {
			{ key = "address", title = "Address", mono = true, width = 260 },
			{ key = "client", title = "Client" },
			{ key = "flags", title = "Flags", width = 90, mono = true, muted = true },
			{ key = "progress", title = "Progress", width = 100 },
			{ key = "down", title = "Down", width = 96, align = "right", mono = true },
			{ key = "up", title = "Up", width = 96, align = "right", mono = true },
		},
		rows = rows,
		empty = "No peers connected",
	}
end

local function files(list: { any }, hash: string)
	local rows: { any } = {}
	for _, file in list do
		table.insert(rows, {
			id = file.id,
			name = ui.row {
				align = "center", gap = "small",
				checkbox {
					checked = file.priority ~= "Skip", label = file.name,
					msg = { file_priority = { hash = hash, id = file.id, priority = if file.priority == "Skip" then 1 else 0 } },
					to = "provider:torrent",
				},
				ui.button { "Rename…", small = true, variant = "ghost", msg = { panel = "rename", old = file.name, hashes = { hash } }, to = "toolbar" },
			},
			size = file.size,
			progress = progress { value = file.progress, detail = file.percent, width = 90, height = 4 },
			priority = pill {
				label = file.priority,
				tone = file.priority == "Skip" and "neutral" or "accent",
				tooltip = "Click: Normal, High, Maximum, Skip",
				msg = { file_priority = { hash = hash, id = file.id, priority = NEXT_PRIORITY[file.priority] or 1 } },
				to = "provider:torrent",
			},
		})
	end
	return table_view {
		id = "riptide-files",
		grow = true,
		sortable = false,
		columns = {
			{ key = "name", title = "Name" },
			{ key = "size", title = "Size", width = 90, align = "right", mono = true },
			{ key = "progress", title = "Progress", width = 110 },
			{ key = "priority", title = "Priority", width = 100 },
		},
		rows = rows,
		empty = "No files yet: the metadata is still coming",
	}
end

local function general(selected: any)
	local rows: { any } = {}
	for _, pair in selected.general do
		table.insert(rows, { pair[1], pair[2] })
	end
	return ui.column {
		grow = true,
		gap = "small",
		scroll = true,
		style = { padding = { 10, 14 } },
		ui.text { selected.name, weight = "semibold" },
		key_values { width = 120, rows = rows },
	}
end

return mod {
	region = "bottom",
	title = "Details",

	init = function()
		return { draft = {}, draft_for = nil } :: any
	end,

	update = function(state, msg)
		-- Typing in the Options tab: kept until saved, for that torrent.
		if type(msg) == "table" and msg.edit then
			if state.draft_for ~= msg.torrent then
				state.draft = {}
				state.draft_for = msg.torrent
			end
			state.draft[msg.edit] = msg.value
		end
		return state
	end,

	view = function(state, app)
		local torrent = app.torrent
		local selected = torrent and torrent.selected
		if not selected then
			return empty_state {
				icon = "mouse-pointer-2",
				title = "No torrent selected",
				message = "Pick one in the list to see its trackers, peers and files.",
			}
		end
		local tab = torrent.choice.tab
		local body
		if tab == "general" then
			body = general(selected)
		elseif tab == "options" then
			body = if selected.options and torrent.selection then riptide_options {
				options = selected.options,
				draft = if state.draft_for == selected.id then state.draft else {},
				target = torrent.selection,
				name = selected.name,
				torrent = selected.id,
			} else loading { block = true }
		elseif selected[tab] == nil then
			body = loading { block = true }
		elseif tab == "trackers" then
			body = trackers(selected.trackers)
		elseif tab == "peers" then
			body = peers(selected.peers)
		else
			body = files(selected.files, selected.id)
		end
		return ui.column {
			grow = true,
			gap = "none",
			tabs {
				variant = "underline",
				selected = tab,
				tabs = TABS,
				event = "tab",
				to = "provider:torrent",
			},
			body,
		}
	end,
}
