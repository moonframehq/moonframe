-- The sandboxes, on the left: what runs now, a square for each, how many
-- were created over the range, and the newest in a table. Everything comes
-- from the `fleet` provider, which also keeps the range, the filter and the
-- moment shown while paused.

local cell_grid = use "cell-grid"
local menu = use "menu"
local pill = use "pill"
local search_field = use "search-field"
local time_bars = use "time-bars"

type State = { open: boolean }

local FLEET = "provider:fleet"
local MARGIN = 16
-- The least a half is laid out in; the shell scrolls sideways under two.
local HALF = 660

local LOOKS = {
	["."] = { color = "#1d1d1a" },
	n = { color = "#fdf3dd", scale = 0.5 },
	t = { color = "#f8cf85" },
	s = { color = "#f0b03f" },
	a = { color = "#4a80e4" },
	b = { color = "#5c90f0" },
	c = { color = "#8fb2f4" },
	d = { color = "#bcd0f8" },
	x = { color = "#4c4c48" },
	y = { color = "#383835" },
}

local RANGES = {
	{ seconds = 60, short = "1m", words = "Past minute", every = 15 },
	{ seconds = 300, short = "5m", words = "Past 5 minutes", every = 60 },
	{ seconds = 900, short = "15m", words = "Past 15 minutes", every = 180 },
}

local FILTERS = {
	{ id = "all", label = "All", count = "created" },
	{ id = "running", label = "Running", count = "running" },
	{ id = "starting", label = "Starting", count = "starting" },
	{ id = "stopping", label = "Stopping", count = "stopping" },
	{ id = "stopped", label = "Stopped", count = "stopped" },
	{ id = "failed", label = "Failed", count = "failed" },
}

local STATUSES: { [string]: { label: string, color: string } } = {
	starting = { label = "Starting", color = "warning" },
	running = { label = "Running", color = "#7fa9f5" },
	stopping = { label = "Stopping", color = "muted-foreground" },
	stopped = { label = "Stopped", color = "muted-foreground" },
	failed = { label = "Failed", color = "danger" },
}

local function time(at: number, seconds: boolean?): string
	return ui.date(at, { date = false, time = if seconds then "seconds" else "minutes" })
end

local function tool(icon: any, tooltip: string, msg: any, on: boolean)
	return ui.row {
		class = "tool",
		width = 34,
		height = 30,
		align = "center",
		justify = "center",
		state = if on then nil else "off",
		tooltip = tooltip,
		accessibility_label = tooltip,
		msg = if on then msg else nil,
		to = if on then FLEET else nil,
		ui.icon { name = icon, size = "small" },
	}
end

local function header(state: State, fleet: any, range: any, wider: any)
	local ranges: { any } = {}
	for _, entry in RANGES do
		table.insert(ranges, { id = entry.short, label = entry.words, checked = entry.seconds == range.seconds, msg = { range = entry.seconds } })
	end
	return ui.column {
		class = "head",
		height = 88,
		shrink = false,
		drag = true,
		ui.row {
			class = "crumbs",
			height = 20,
			align = "center",
			ui.text { "Apps", tone = "muted" },
			ui.text { "/", class = "slash" },
			"coding-agents",
		},
		ui.row {
			align = "center",
			style = { gap = 8 },
			ui.text { "Sandboxes", class = "title" },
			ui.row {
				class = "live",
				height = 24,
				align = "center",
				msg = "live",
				to = FLEET,
				tooltip = if fleet.live then "Updating four times a second" else "Go back to now",
				ui.row { width = 8, height = 8, shrink = false, style = { background = if fleet.live then "success" else "warning", radius = 4 } },
				if fleet.live then "Live" else "Paused",
			},
			ui.spacer(),
			ui.row {
				class = "tools",
				shrink = false,
				tool("rewind", "Back 5 seconds", "back", fleet.can_back),
				tool(if fleet.live then "pause" else "play", if fleet.live then "Pause" else "Go on", "pause", true),
				tool("fast-forward", "Forward 5 seconds", "forward", fleet.can_forward),
			},
			ui.popover {
				open = state.open,
				dismiss = "close",
				side = "bottom",
				align = "end",
				width = 190,
				content = menu { items = ranges },
				ui.row {
					class = "control",
					height = 30,
					shrink = false,
					align = "center",
					selected = state.open,
					msg = "open",
					ui.text { range.short, weight = "medium" },
					ui.text { `{time(fleet.at - range.seconds)} – {if fleet.live then "now" else time(fleet.at, true)}`, wrap = false },
					ui.icon { name = "chevron-down", size = "small", tone = "muted" },
				},
			},
			ui.row {
				class = "control",
				width = 32,
				height = 30,
				shrink = false,
				align = "center",
				justify = "center",
				style = { padding = 0 },
				state = if wider then nil else "off",
				tooltip = "A longer range",
				accessibility_label = "A longer range",
				msg = if wider then { range = wider.seconds } else nil,
				to = if wider then FLEET else nil,
				ui.icon { name = "zoom-out", size = "small" },
			},
		},
	}
end

local function stat(label: string, value: number, note: string, chart: Element | false, width: number)
	return ui.row {
		class = "stat",
		width = width,
		height = 98,
		shrink = false,
		align = "center",
		justify = "between",
		ui.column {
			style = { gap = 1 },
			ui.text { label, tone = "muted", wrap = false },
			ui.text { ui.number(value), class = "figure" },
			ui.text { note, tone = "muted", size = 12, wrap = false },
		},
		chart,
	}
end

local function curve(points: { number }, width: number)
	return ui.line { points = points, area = true, dots = "last", stroke = 1.5, width = width, height = 46, class = "curve" }
end

-- The last seconds as thin bars from zero, the newest at the right.
local function second_bars(seconds: { number }, width: number)
	local most = math.max(1, table.unpack(seconds))
	local count = math.min(#seconds, math.floor(width / 4))
	local bars: { Element } = {}
	for index = #seconds - count + 1, #seconds do
		table.insert(bars, ui.row { class = "second", width = 2.5, height = math.max(1, seconds[index] / most * 38), shrink = false })
	end
	return ui.row { height = 46, shrink = false, align = "end", style = { gap = 1.5 }, table.unpack(bars) }
end

local function key(color: string, label: string, count: number)
	return ui.row {
		align = "center",
		style = { gap = 6 },
		ui.row { width = 9, height = 9, shrink = false, style = { background = color, radius = 2 } },
		ui.text { label, tone = "muted" },
		-- A width of its own keeps the legend still as counts change.
		ui.row { width = 26, ui.text { ui.number(count), weight = "medium" } },
	}
end

local function filters(fleet: any, width: number)
	local chips: { Element } = {}
	for _, filter in FILTERS do
		local on = fleet.filter == filter.id
		table.insert(chips, ui.row {
			class = "filter",
			height = 30,
			shrink = false,
			align = "center",
			selected = on,
			msg = { filter = filter.id },
			to = FLEET,
			filter.label,
			ui.row { class = "filter-count", selected = on, ui.text { ui.number(fleet[filter.count]) } },
		})
	end
	local search = search_field { id = "search", placeholder = "Search sandboxes…", change = "query", to = FLEET, icon = true, grow = true }
	local row = { shrink = false, align = "center", wrap = true, style = { gap = 7 } } :: any
	-- Beside the filters where there is room, else above them.
	if width < 860 then
		for index, chip in chips do
			row[index] = chip
		end
		return ui.column { shrink = false, style = { gap = 8 }, ui.row { search }, ui.row(row) }
	end
	row[1] = search
	for index, chip in chips do
		row[index + 1] = chip
	end
	return ui.row(row)
end

-- The table's columns, as shares of its width; the actions take the rest.
local HEADINGS = { "Created", "Sandbox ID", "Time to Interactive", "Lifetime", "Status" }
local SHARES = { 0.15, 0.29, 0.21, 0.13, 0.13 }

local function table_row(props: any, width: number, content: { Element }, last: Element)
	for index, cell in content do
		table.insert(props, ui.row { width = math.floor(width * SHARES[index]), shrink = false, align = "center", cell })
	end
	table.insert(props, ui.spacer())
	table.insert(props, last)
	return ui.row(props)
end

local function action(icon: any, tooltip: string, msg: any, on: boolean)
	return ui.row {
		class = "action",
		width = 24,
		height = 24,
		align = "center",
		justify = "center",
		state = if on then nil else "off",
		tooltip = tooltip,
		accessibility_label = tooltip,
		msg = if on then msg else nil,
		to = if on then FLEET else nil,
		ui.icon { name = icon, size = "small" },
	}
end

local function listing(fleet: any, width: number)
	local headings: { Element } = {}
	for _, heading in HEADINGS do
		table.insert(headings, ui.text { heading, tone = "muted", wrap = false })
	end
	local rows: { Element } = {
		table_row({ class = "sandbox-head", height = 36, shrink = false, align = "center" }, width, headings, ui.text { "Actions", tone = "muted" }),
	}
	for _, row in fleet.rows do
		local status = STATUSES[row.status] or STATUSES.stopped
		local here = row.status ~= "stopped" and row.status ~= "failed"
		table.insert(rows, table_row(
			{ class = "sandbox", height = 38, shrink = false, align = "center", selected = fleet.pick == row.id },
			width,
			{
				ui.text { time(row.created, true), wrap = false },
				ui.row {
					align = "center",
					style = { gap = 9 },
					ui.row { class = "tile", width = 24, height = 24, shrink = false, align = "center", justify = "center", ui.icon { name = "box", size = 13 } },
					ui.text { row.id, class = "mono", wrap = false },
				},
				ui.text { if row.ready then `{ui.number(row.ready)}ms` else "–", class = "mono" },
				ui.text { if row.life then string.format("%.2fs", row.life) else "–", class = "mono" },
				pill { label = status.label, color = status.color },
			},
			ui.row {
				style = { gap = 4 },
				action("locate-fixed", "Show it in the grid", { pick = row.id }, here),
				action("square", "Stop it", { stop = row.id }, here and row.status ~= "stopping" and fleet.live == true),
			}
		))
	end
	if #fleet.rows == 0 then
		table.insert(rows, ui.row { height = 72, shrink = false, align = "center", justify = "center", ui.text { "No sandboxes match", tone = "muted" } })
	end
	-- Far more have stopped than are kept to list or to find.
	if fleet.filter == "stopped" or fleet.query ~= "" then
		table.insert(rows, ui.row {
			class = "sandbox-note",
			height = 34,
			shrink = false,
			align = "center",
			ui.text { `Of the stopped sandboxes, only the last {ui.number(fleet.kept)} are listed`, tone = "muted", size = 12 },
		})
	end
	return ui.column { class = "card", shrink = false, table.unpack(rows) }
end

return mod {
	styles = {
		[".head"] = { padding = { 0, 16 }, gap = 2 },
		-- Room for the window's traffic lights.
		[".crumbs"] = { padding = { 0, 0, 0, 68 }, gap = 7, margin = { 11, 0, 6, 0 } },
		[".slash"] = { color = "muted-foreground/50" },
		[".title"] = { size = 21, weight = "medium" },
		[".live"] = { border = "all", border_color = "border", radius = 12, padding = { 0, 10, 0, 8 }, gap = 6 },
		[".live:hover"] = { background = "list-hover" },
		[".tools"] = { border = "all", border_color = "border", radius = 7, background = "card", gap = 0, clip = true },
		[".tool:hover"] = { background = "list-hover" },
		[".tool:off"] = { opacity = 0.35 },
		[".page"] = { padding = { 0, 16, 16, 16 }, gap = 12 },
		[".card"] = { background = "card", border = "all", border_color = "border", radius = 8, gap = 0 },
		[".card-head"] = { padding = { 0, 16 }, gap = 16, border = "bottom", border_color = "border" },
		[".stat"] = { background = "card", border = "all", border_color = "border", radius = 8, padding = { 0, 14, 0, 16 }, gap = 8 },
		[".figure"] = { size = 25, weight = "medium" },
		[".curve"] = { color = "#6b9bf5", background = "accent/18" },
		[".second"] = { background = "accent", radius = 1 },
		[".filter"] = { border = "all", border_color = "border", radius = 7, padding = { 0, 6, 0, 10 }, gap = 7, background = "card" },
		[".filter:hover"] = { background = "list-hover" },
		[".filter:selected"] = { background = "accent/22", border_color = "accent/60" },
		[".filter-count"] = { background = "foreground/8", radius = 5, padding = { 0, 6 }, size = 12 },
		[".filter-count:selected"] = { background = "accent/45" },
		[".search-field"] = { background = "card", radius = 7, padding = { 0, 10 } },
		[".sandbox-head"] = { padding = { 0, 16 }, gap = 0, border = "bottom", border_color = "border" },
		[".sandbox"] = { padding = { 0, 16 }, gap = 0, border = "bottom", border_color = "border/60" },
		[".sandbox:hover"] = { background = "foreground/3" },
		[".sandbox:selected"] = { background = "accent/14" },
		[".sandbox-note"] = { padding = { 0, 16 } },
		[".tile"] = { border = "all", border_color = "border", radius = 6, color = "muted-foreground" },
		[".mono"] = { font = "mono", size = 12.5 },
		[".action"] = { radius = 5, color = "muted-foreground" },
		[".action:hover"] = { background = "foreground/8", color = "foreground" },
		[".action:off"] = { opacity = 0.3 },
	},

	init = function(): State
		return { open = false }
	end,

	update = function(state: State, msg)
		if msg == "open" then
			state.open = not state.open
		elseif msg == "close" then
			state.open = false
		elseif type(msg) == "table" and msg.range then
			state.open = false
			return { to = FLEET, msg = { range = msg.range } }
		end
		return
	end,

	view = function(state: State, app)
		local fleet = app.fleet
		if not fleet then
			return ui.column { grow = true }
		end
		local range, wider = RANGES[2], nil
		for index, entry in RANGES do
			if entry.seconds == fleet.range then
				range, wider = entry, RANGES[index + 1]
			end
		end

		-- Everything is laid out in pixels from the window's width.
		local width = math.max(HALF, (app.window.width or 1720) // 2) - 2 * MARGIN
		local third = math.floor((width - 24) / 3)
		-- No chart where the words need all the room.
		local room = third - 180
		local chart = math.max(60, room)
		local function beside(drawn: Element): Element | false
			return room >= 40 and drawn
		end
		-- Half pixels are whole ones on a Retina display.
		local pitch = math.floor((width - 32) / fleet.columns * 2) / 2

		return ui.column {
			grow = true,
			gap = "none",
			header(state, fleet, range, wider),
			ui.column {
				class = "page",
				grow = true,
				scroll = true,
				scrollbar = false,
				ui.row {
					shrink = false,
					style = { gap = 12 },
					stat("Concurrent sandboxes", fleet.active, `{fleet.running} running · {fleet.starting} starting`, beside(curve(fleet.concurrent, chart)), third),
					stat("Sandboxes created", fleet.created, range.words, beside(curve(fleet.total, chart)), third),
					stat("Created per second", fleet.rate, `{if fleet.live then "Right now" else "Then"} · peak {fleet.peak}`, beside(second_bars(fleet.seconds, chart)), third),
				},
				ui.column {
					class = "card",
					shrink = false,
					ui.row {
						class = "card-head",
						height = 40,
						shrink = false,
						align = "center",
						ui.text { "Active sandboxes", weight = "medium" },
						ui.spacer(),
						key("warning", "Starting", fleet.starting),
						key("accent", "Running", fleet.running),
						key("#4c4c48", "Stopping", fleet.stopping),
					},
					ui.row {
						justify = "center",
						style = { padding = { 14, 0 } },
						cell_grid { cells = fleet.cells, columns = fleet.columns, pitch = pitch, gap = if pitch >= 17 then 3 else 2.5, looks = LOOKS, picked = fleet.picked },
					},
				},
				ui.column {
					class = "card",
					shrink = false,
					ui.row { class = "card-head", height = 40, shrink = false, align = "center", ui.text { "Sandboxes created", weight = "medium" } },
					ui.column {
						style = { padding = { 16, 16, 6, 16 } },
						time_bars {
							start = fleet.buckets.start,
							step = fleet.buckets.step,
							values = fleet.buckets.values,
							width = width - 34,
							every = range.every,
							label = function(at)
								return time(at, range.every < 60)
							end,
						},
					},
				},
				filters(fleet, width),
				listing(fleet, width - 34),
			},
		}
	end,
}
