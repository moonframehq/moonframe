-- Riptide's speed graph, down and up over a period, for the Statistics
-- page and a torrent's Speed tab. Built from a `chart` the torrent provider
-- publishes (crates/moonframe-torrent/src/stats.rs): the speeds in a unit
-- that suits them, the axis and the labels, and the gaps in the record
-- (Riptide or the engine not running, or the VPN guard holding torrents)
-- shaded rather than drawn as zero traffic. The period picker sends
-- `stats_period` to the provider, which any mod may send.

local segmented = use "segmented"
local series_chart = use "series-chart"

type Props = {
	chart: any,
	-- The period shown, for the picker above the graph.
	period: string,
	width: number?,
	height: number?,
	-- The point the next click ends a span at, and the span picked.
	pin: number?,
	span: any,
	-- Clicks pick a span (`stats_pin` to the provider); off, they do nothing.
	pick: boolean?,
}

local PERIODS = {
	{ id = "30m", label = "30 min" },
	{ id = "day", label = "Day" },
	{ id = "week", label = "Week" },
	{ id = "month", label = "Month" },
}

local HELD = "warning/18"
local SPAN = "accent/14"

local function key(color: string?, text: string)
	return ui.row {
		align = "center",
		gap = "small",
		ui.row { class = if color then nil else "series-chart-band", width = 10, height = 10, style = if color then { background = color } else nil },
		ui.text { text, size = "small", tone = "muted", wrap = false },
	}
end

return component {
	title = "Riptide Speed",
	category = "Riptide",
	icon = "activity",
	description = "Riptide's speed graph: down and up over a period from the torrent provider's statistics, with gaps in the record shaded.",
	when = "The Statistics page and a torrent's Speed tab in Riptide.",
	props = {
		["chart"] = "the provider's `chart`: series, max, ticks, unit, labels, titles, bands",
		["period"] = "the period shown: 30m, day, week or month",
		["width"] = "the plot's width in pixels (default 640)",
		["height"] = "the plot's height in pixels (default 180)",
		["pin"] = "the point a span starts at, crosshair pinned there",
		["span"] = "the span picked: { from, to }",
		["pick"] = "clicks pick a span, sent to the provider",
	},
	example = {
		period = "30m",
		width = 360,
		height = 120,
		chart = {
			series = { { points = { 120, 340, 0, 0, 280, 610, 590 } }, { points = { 820, 900, 0, 0, 760, 980, 1010 } } },
			max = 1000,
			ticks = { "1000", "750", "500", "250", "0" },
			unit = " KiB/s",
			labels = { { index = 1, text = "14:00" }, { index = 7, text = "14:30" } },
			bands = { { from = 3, to = 4, kind = "offline" } },
		},
	},

	build = function(props: Props)
		local chart = props.chart
		local bands: { any } = {}
		local offline, held = false, false
		for _, band in chart.bands do
			if band.kind == "held" then
				held = true
				table.insert(bands, { from = band.from, to = band.to, color = HELD })
			else
				offline = true
				table.insert(bands, { from = band.from, to = band.to })
			end
		end
		local span = props.span
		if span and span.from and span.to and span.to > span.from then
			table.insert(bands, { from = span.from, to = span.to, color = SPAN })
		end
		local header: { [any]: any } = { align = "center", gap = "normal" }
		if offline then
			table.insert(header, key(nil, "Not recorded"))
		end
		if held then
			table.insert(header, key(HELD, "VPN guard held torrents"))
		end
		table.insert(header, ui.spacer())
		table.insert(header, segmented {
			small = true, options = PERIODS, selected = props.period, event = "stats_period", to = "provider:torrent",
		})
		local graph = series_chart {
			width = props.width,
			height = props.height,
			series = {
				{ name = "Down", color = "accent", points = chart.series[1].points },
				{ name = "Up", color = "success", points = chart.series[2].points },
			},
			max = chart.max,
			ticks = chart.ticks,
			unit = chart.unit,
			labels = chart.labels,
			titles = chart.titles,
			bands = bands,
			pinned = props.pin,
			event = if props.pick then "stats_pin" else "point",
			to = if props.pick then "provider:torrent" else nil,
		}
		return ui.column {
			gap = "small",
			hug = true,
			ui.row(header),
			graph,
		}
	end,
}
