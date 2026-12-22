-- The selected torrent's details, under the list: General, Trackers (their
-- passkeys hidden), Peers, Files, Options (riptide-options: limits, share
-- limits, download order, queue), Speed (its graph, from the provider's
-- statistics), Pieces, HTTP sources (not for private torrents) and the
-- Journal. The torrent provider fetches only the open tab's list, every two
-- seconds while it shows. With several torrents checked, what they come to
-- together instead. This mod keeps only what is being typed and which menu
-- or question is open (what is typed in Options, per torrent, until saved);
-- every change goes to the provider from the control clicked.

local checkbox = use "checkbox"
local empty_state = use "empty-state"
local key_values = use "key-values"
local loading = use "loading"
local pill = use "pill"
local progress = use "progress"
local riptide_journal = use "riptide-journal"
local riptide_options = use "riptide-options"
local riptide_peers = use "riptide-peers"
local riptide_pieces = use "riptide-pieces"
local riptide_sources = use "riptide-sources"
local speed = use "riptide-speed"
local table_view = use "table"
local tabs = use "tabs"

local TABS = {
	{ closable = false, id = "general", label = "General", icon = "info" },
	{ closable = false, id = "trackers", label = "Trackers", icon = "network" },
	{ closable = false, id = "peers", label = "Peers", icon = "users" },
	{ closable = false, id = "files", label = "Files", icon = "folder" },
	{ closable = false, id = "options", label = "Options", icon = "sliders-horizontal" },
	{ closable = false, id = "speed", label = "Speed", icon = "activity" },
	{ closable = false, id = "pieces", label = "Pieces", icon = "grid-3x3" },
	{ closable = false, id = "sources", label = "HTTP sources", icon = "globe" },
	{ closable = false, id = "journal", label = "Journal", icon = "scroll-text" },
}

-- What this mod keeps: the peer whose menu is open, the peer a ban is
-- asked for, the peers and web seeds being typed, and the seed edited.
type State = {
	menu: string?,
	ban: string?,
	peers: string?,
	source: string?,
	editing: { from: string, text: string }?,
	-- The provider's last `acted.seq` seen.
	acted: number?,
	-- The torrent all of the above is about: picking another drops it.
	hash: string?,
	-- What is typed in the Options tab, until saved, and for which torrent.
	draft: { [string]: any },
	draft_for: string?,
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

-- Several checked torrents: their sizes, speeds, ratio and states.
local function summary(together: any)
	local rows: { any } = {}
	for _, pair in together.general do
		table.insert(rows, { pair[1], pair[2] })
	end
	local states: { [any]: any } = { gap = "small", wrap = true }
	for _, state in together.states do
		table.insert(states, pill { label = `{state.label} {state.count}`, tone = if state.tone == "muted" then "neutral" else state.tone })
	end
	return ui.column {
		grow = true,
		gap = "small",
		scroll = true,
		style = { padding = { 10, 14 } },
		ui.text { `{together.count} torrents checked`, weight = "semibold" },
		ui.row(states),
		key_values { width = 160, rows = rows },
	}
end

return mod {
	region = "bottom",
	title = "Details",

	init = function(): State
		return { draft = {} }
	end,

	subscribe = { "provider/torrent" },

	-- Only what the view shows: nothing here reaches the provider.
	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.topic == "provider/torrent" then
			-- Another torrent picked: what was typed or open was about the
			-- last one.
			local selected = msg.value and msg.value.selected
			local hash = selected and selected.id
			if hash ~= state.hash then
				state.hash = hash
				state.menu = nil
				state.ban = nil
				state.peers = nil
				state.source = nil
				state.editing = nil
			end
			-- The provider took what was typed: clear what sent it.
			local acted = msg.value and msg.value.acted
			if acted and acted.seq ~= state.acted then
				if state.acted ~= nil then
					if acted.kind == "add_peers" then
						state.peers = nil
					elseif acted.kind == "ban_peers" then
						state.ban = nil
					elseif acted.kind == "web_seed" then
						state.source = nil
						state.editing = nil
					end
				end
				state.acted = acted.seq
			end
			return state
		end
		-- Typing in the Options tab: kept until saved, for that torrent.
		if type(msg) == "table" and msg.edit then
			if state.draft_for ~= msg.torrent then
				state.draft = {}
				state.draft_for = msg.torrent
			end
			state.draft[msg.edit] = msg.value
			return state
		end
		if msg == "peer-menu-close" then
			state.menu = nil
		elseif msg == "peer-ban-cancel" then
			state.ban = nil
		elseif msg == "peers-add" then
			state.peers = ""
		elseif msg == "peers-add-cancel" then
			state.peers = nil
		elseif msg == "source-edit-cancel" then
			state.editing = nil
		elseif type(msg) == "table" then
			if msg.peer_menu then
				state.menu = msg.peer_menu
			elseif msg.peer_ban then
				state.menu = nil
				state.ban = msg.peer_ban
			elseif msg.source_edit then
				state.editing = { from = msg.source_edit, text = msg.source_edit }
			elseif msg.msg == "peers-typed" then
				state.peers = msg.value
			elseif msg.msg == "source-typed" then
				state.source = msg.value
			elseif msg.msg == "source-edit-typed" and state.editing then
				state.editing.text = msg.value
			end
		end
		return state
	end,

	view = function(state: State, app)
		local torrent = app.torrent
		local selected = torrent and torrent.selected
		if torrent and torrent.summary then
			return summary(torrent.summary)
		end
		if not selected then
			return empty_state {
				icon = "mouse-pointer-2",
				title = "No torrent selected",
				message = "Pick one in the list to see its trackers, peers and files.",
			}
		end
		local tab = torrent.choice.tab
		local shown = TABS
		if selected.private then
			shown = {}
			for _, entry in TABS do
				if entry.id ~= "sources" then
					table.insert(shown, entry)
				end
			end
		end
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
			body = riptide_peers {
				peers = selected.peers, hash = selected.id, private = selected.private,
				menu = state.menu, ban = state.ban, adding = state.peers, to = "details",
			}
		elseif tab == "pieces" then
			body = riptide_pieces { pieces = selected.pieces }
		elseif tab == "sources" then
			body = riptide_sources {
				sources = selected.sources, hash = selected.id,
				adding = state.source, editing = state.editing, to = "details",
			}
		elseif tab == "journal" then
			body = riptide_journal { journal = selected.journal }
		elseif tab == "speed" then
			local s = selected.speed
			body = ui.column { grow = true, scroll = true, style = { padding = { 10, 14 } }, speed { chart = s.chart, period = s.period, width = 760, height = 120 } }
		else
			body = files(selected.files, selected.id)
		end
		return ui.column {
			grow = true,
			gap = "none",
			tabs {
				variant = "underline",
				selected = tab,
				tabs = shown,
				event = "tab",
				to = "provider:torrent",
			},
			body,
		}
	end,
}
