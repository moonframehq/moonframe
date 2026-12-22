-- The Statistics page: speeds down and up over a period, the totals beside
-- the period before, the ratio as it went, what uploaded most (torrents,
-- trackers, categories), the hours of the week and the year. The torrent
-- provider records whatever shows and publishes `statistics` only while
-- this page does (crates/moonframe-torrent/src/stats.rs).
--
-- Clicking two points of the graph picks the span between them and lists
-- the torrents that moved in it. Export saves the period as CSV to a file
-- picked with `app:pick`; the Save button sends it straight to the
-- provider, so this mod is among its writers.

local card = use "card"
local contribution_graph = use "contribution-graph"
local heat_grid = use "heat-grid"
local loading = use "loading"
local speed = use "riptide-speed"
local sparkline = use "sparkline"
local stat_tile = use "stat-tile"
local table_view = use "table"

type State = { export: string?, acted: number? }

local PROVIDER = "provider:torrent"
local WIDTH = 1040
-- Bars the ratio's sparkline keeps, so it fits its tile.
local RATIO_BARS = 48

-- Every few points of the ratio, the last always kept.
local function thin(values: { number }): { number }
	local step = math.max(1, math.ceil(#values / RATIO_BARS))
	local out: { number } = {}
	for index = #values, 1, -step do
		table.insert(out, 1, values[index])
	end
	return out
end

local function top(id: string, title: string, rows: { any }, empty: string)
	local list: { any } = {}
	for _, row in rows do
		table.insert(list, {
			id = row.id,
			label = row.label,
			up = row.up,
			share = `{math.round(row.share * 100)}%`,
			ratio = row.ratio,
		})
	end
	return ui.column {
		grow = true,
		gap = "small",
		ui.text { title, weight = "medium" },
		table_view {
			id = id,
			bordered = true,
			sortable = false,
			rows = list,
			empty = empty,
			columns = {
				{ key = "label", title = "Name" },
				{ key = "up", title = "Uploaded", width = 92, align = "right", mono = true },
				{ key = "share", title = "Share", width = 60, align = "right", muted = true },
				{ key = "ratio", title = "Ratio", width = 60, align = "right", mono = true },
			},
		},
	}
end

local function span(picked: any)
	local rows: { any } = {}
	for _, row in picked.torrents do
		table.insert(rows, { id = row.id, label = row.label, up = row.up, down = row.down })
	end
	return card {
		title = picked.title,
		subtitle = `{picked.up} up · {picked.down} down`,
		actions = { ui.button { "Clear", small = true, variant = "ghost", msg = { stats_pin = false }, to = PROVIDER } },
		table_view {
			id = "riptide-span",
			sortable = false,
			rows = rows,
			empty = "Nothing moved then",
			event = "focus",
			to = PROVIDER,
			columns = {
				{ key = "label", title = "Torrent" },
				{ key = "up", title = "Up", width = 92, align = "right", mono = true },
				{ key = "down", title = "Down", width = 92, align = "right", mono = true },
			},
		},
	}
end

local function export_bar(path: string)
	return ui.row {
		align = "center",
		gap = "small",
		ui.icon { "file-spreadsheet", tone = "muted" },
		ui.text { `Save this period's graph to {path}`, tone = "muted", truncate = true },
		ui.spacer(),
		ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel-export" },
		ui.button { "Save", small = true, variant = "primary", msg = { stats_export = { path = path } }, to = PROVIDER },
	}
end

return mod<<State>> {
	region = "statistics",
	title = "Statistics",
	subscribe = { "provider/torrent" },

	init = function()
		return {} :: any
	end,

	update = function(state, msg)
		if msg == "export" then
			return state, { {
				to = "app:pick",
				msg = { kind = "save", name = "riptide-statistics.csv", types = { "csv" }, prompt = "Export", reply = { picked_export = true } },
			} }
		elseif msg == "cancel-export" then
			state.export = nil
		elseif type(msg) == "table" then
			if msg.picked_export and type(msg.path) == "string" then
				-- Only shown: the Save button sends it, from the click.
				state.export = msg.path
			elseif msg.topic == "provider/torrent" then
				local acted = msg.value and msg.value.acted
				if acted and acted.seq ~= state.acted then
					if state.acted ~= nil and acted.kind == "stats_export" then
						state.export = nil
					end
					state.acted = acted.seq
				end
			end
		end
		return state
	end,

	view = function(state, app)
		local torrent = app.torrent
		local stats = torrent and torrent.statistics
		if stats and stats.loading and stats.problem then
			return ui.column {
				grow = true,
				style = { padding = 24 },
				ui.text { stats.problem, tone = "danger" },
			}
		end
		if not stats or stats.loading then
			return loading { block = true, text = "Reading the history…" }
		end
		local totals = stats.totals
		local body: { [any]: any } = {
			grow = true,
			gap = "normal",
			scroll = true,
			style = { padding = 24 },
			ui.row {
				align = "center",
				ui.text { "Statistics", size = "large", weight = "bold" },
				ui.spacer(),
				ui.button { "Export CSV…", icon = "download", small = true, variant = "outline", msg = "export" },
			},
		}
		if stats.problem then
			table.insert(body, ui.text { stats.problem, tone = "danger" })
		end
		if state.export then
			table.insert(body, export_bar(state.export))
		end
		if not stats.recorded then
			table.insert(body, ui.text {
				"Nothing recorded in this period yet. Riptide records while it runs, whichever page shows.",
				tone = "muted",
			})
		end
		table.insert(body, ui.row {
			gap = "normal",
			ui.column { grow = true, stat_tile {
				label = "Uploaded", value = totals.up, icon = "arrow-up", delta = totals.up_delta, detail = `{totals.up_before} the period before`,
			} },
			ui.column { grow = true, stat_tile {
				label = "Downloaded", value = totals.down, icon = "arrow-down", delta = totals.down_delta, good = "down",
				detail = `{totals.down_before} the period before`,
			} },
			ui.column { grow = true, stat_tile {
				label = "Ratio", value = totals.ratio, icon = "repeat", detail = `{totals.ratio_before} the period before`,
				sparkline { values = thin(stats.ratio), samples = RATIO_BARS, height = 18, hot = 2 },
			} },
		})
		table.insert(body, speed {
			chart = stats.chart, period = stats.period, width = WIDTH, height = 200,
			pin = stats.pin, span = stats.span, pick = true,
		})
		table.insert(body, ui.text {
			if stats.pin then "Click another point to end the span." else "Click two points of the graph to see what moved between them.",
			tone = "muted", size = "small",
		})
		if stats.span then
			table.insert(body, span(stats.span))
		end
		table.insert(body, ui.row {
			gap = "normal",
			align = "start",
			top("riptide-top-torrents", "Torrents", stats.top.torrents, "Nothing uploaded"),
			top("riptide-top-trackers", "Trackers", stats.top.trackers, "No tracker"),
			top("riptide-top-categories", "Categories", stats.top.categories, "No category"),
		})
		table.insert(body, ui.row {
			gap = "large",
			align = "start",
			ui.column {
				gap = "small",
				ui.text { "Hours of the week", weight = "medium" },
				ui.text { "Upload over the last four weeks, Monday at the top", tone = "muted", size = "small" },
				heat_grid {
					rows = 7, levels = 4, size = 11, gap = 3, color = "success",
					columns = stats.week.columns, tooltips = stats.week.tooltips, labels = stats.week.labels,
				},
			},
			ui.column {
				gap = "small",
				ui.text { "The year", weight = "medium" },
				contribution_graph {
					start = stats.year.start, days = stats.year.days, week_start = "monday",
					noun = "MiB uploaded", nouns = "MiB uploaded", color = "success",
				},
			},
		})
		return ui.column(body)
	end,
}
