-- The Log page (View > Log): the engine's main log or its peers log,
-- newest first, with the levels to show and a find bar that keeps only
-- the lines holding its words. qBittorrent's own log, or with Riptide's
-- engine what libtorrent reported. The provider reads it only while this
-- page shows and masks tracker addresses in it. It changes nothing.

local checkbox = use "checkbox"
local error_state = use "error-state"
local find_bar = use "find-bar"
local loading = use "loading"
local pill = use "pill"
local segmented = use "segmented"
local table_view = use "table"

local PROVIDER = "provider:torrent"

local LEVELS = {
	{ id = "normal", label = "Normal", tone = "neutral" },
	{ id = "info", label = "Info", tone = "info" },
	{ id = "warning", label = "Warning", tone = "warning" },
	{ id = "critical", label = "Critical", tone = "danger" },
}

local TONES = {}
for _, level in LEVELS do
	TONES[level.id] = level.tone
end

local function view(change: any)
	return { { to = PROVIDER, msg = { log_view = change } } }
end

return mod {
	region = "log",
	subscribe = { "provider/torrent" },
	title = "Log",

	init = function()
		return {} :: any
	end,

	update = function(state, msg)
		if type(msg) == "table" then
			if msg.select then
				return state, view { kind = msg.select }
			elseif msg.level then
				return state, view { level = msg.level }
			elseif msg.msg == "query" then
				return state, view { query = msg.value or "" }
			end
		end
		return state
	end,

	view = function(_, app)
		local torrent = app.torrent
		local log = torrent and torrent.log
		if not log then
			return loading { block = true, text = "Reading the log…" }
		end
		local peers = log.kind == "peers"
		local shown = {}
		for _, level in log.levels do
			shown[level] = true
		end
		local bar: { [any]: any } = {
			gap = "normal",
			align = "center",
			style = { padding = { 8, 12 } },
			segmented {
				small = true,
				selected = log.kind,
				options = { { id = "main", label = "Main", icon = "scroll-text" }, { id = "peers", label = "Peers", icon = "users" } },
			},
		}
		if not peers then
			for _, level in LEVELS do
				table.insert(bar, checkbox { label = level.label, checked = shown[level.id] == true, msg = { level = level.id } })
			end
		end
		table.insert(bar, ui.spacer())
		table.insert(bar, find_bar { id = "log-find", value = log.query, count = log.shown, change = "query", closable = false, width = 280 })
		local rows = log.rows
		-- Where the find bar's words are in a line, to mark them.
		local needle = string.lower(log.query)
		local function marks(text: string): { { number } }?
			if needle == "" then
				return nil
			end
			local first, last = string.find(string.lower(text), needle, 1, true)
			return if first and last then { { first, last } } else nil
		end
		local columns = {
			{ key = "time", title = "Time", width = 150, mono = true, muted = true, sortable = false },
			{ key = "level", title = if peers then "" else "Level", width = if peers then 8 else 90, sortable = false },
			{ key = "text", title = if peers then "Peer" else "Message", sortable = false },
		}
		return ui.column {
			grow = true,
			gap = "none",
			ui.row(bar),
			ui.divider(),
			if log.error then error_state { title = "Couldn't read the log", details = log.error, retry = { log_view = {} }, to = PROVIDER } else nil,
			table_view {
				grow = true,
				zebra = true,
				sortable = false,
				columns = columns,
				count = #rows,
				event = "line",
				row = function(index: number)
					local row: any = rows[index]
					return {
						id = row.id,
						time = row.time,
						level = if peers then "" else pill { label = row.level, tone = TONES[row.level] or "neutral" },
						text = ui.text { row.text, truncate = true, tooltip = row.text, marks = marks(row.text) },
					}
				end,
				scroll_to = { row = 1, seq = { log.kind, log.query } },
				empty = if log.total > 0 then "No line matches" else "Nothing logged yet",
			},
		}
	end,
}
