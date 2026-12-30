-- A controlled monitor. Data and a video element can come from the caller,
-- but this view never looks up a provider, opens a path or sends to one.
local frame = use "live-instruments-frame"
local scopes = use "live-instruments-scopes"
local slider = use "slider"

type Props = {
	source: string?,
	reading: any,
	video: Element?,
	stats: any,
	width: number?,
	controls: boolean?,
	parade: boolean?,
	linear: boolean?,
	exposure: number?,
	provenance: Element?,
}

local function valid(value: any): boolean
	return type(value) == "number" and value >= 0 and value < 1e12
end

local function number(value: any, format: string): string
	return if valid(value) then string.format(format, value) else "—"
end

local function percent(value: any): string
	return if valid(value) and value <= 1 then string.format("%.1f%%", value * 100) else "—"
end

local function meter(label: string, value: string): Element
	return ui.column {
		grow = true, gap = "small",
		ui.text { label, tone = "muted", size = "small", truncate = true },
		ui.text { value, style = { font = "mono" }, truncate = true },
	}
end

local function telemetry(a: Element, b: Element, c: Element): Element
	return ui.row { gap = "normal", shrink = false, style = { padding = { 6, 0 } }, a, b, c }
end

return component {
	title = "Live Instruments",
	category = "Simple",
	icon = "activity",
	description = "Monitor a video frame beside its RGB scopes, exposure, clipping and timing.",
	when = "Display supplied frames or measurements. For a local synthetic source open the Live Instruments activity and press Start.",
	props = {
		["source"] = "display name only",
		["reading"] = "snapshot with frame, width, height, preview (rows of #rrggbb), exposure, luma and clipped fractions, fps, rate, late, samples, tones (3 count arrays), waveform (3 arrays of {low, high} bands) and scope (flat Cb, Cr pairs)",
		["video"] = "optional caller-built video element in place of the portable preview",
		["stats"] = "optional viewer telemetry from ui.video, including fps, skipped and latency",
		["width"] = "available width, in points. Narrow monitors stack the scopes below the picture",
		["controls"] = "enable local {instrument = 'exposure', value}, {instrument = 'parade'} and {instrument = 'linear'} events",
		["exposure"] = "requested slider value, 0.25 to 2. The reading shows the gain actually applied",
		["parade"] = "separate the waveform channels",
		["linear"] = "linear histogram scale instead of log",
		["provenance"] = "optional ui.text badge supplied by the measuring host. Defaults to Supplied data",
	},
	example = {
		width = 560, source = "Reference strip",
		reading = {
			frame = 1, preview = { { "#c27358", "#e5b272", "#e2e0b8", "#87bdaf", "#6589b2" } },
			tones = { { 0, 1, 4, 1 }, { 1, 2, 3, 2 }, { 2, 4, 0, 1 } },
			scope = { 0.1, 0.2, 0.22, -0.13, -0.15, -0.28 },
		},
	},

	build = function(props: Props)
		local supplied = type(props.reading) == "table"
		local data = if supplied then props.reading else {}
		local video = if type(props.video) == "table" and props.video.type == "video" then props.video else nil
		local badge = if type(props.provenance) == "table" and props.provenance.type == "text" then props.provenance else nil
		local width = if valid(props.width) then math.clamp(math.floor(props.width :: number), 252, 1440) else 540
		local wide = width >= 650
		local side = if wide then math.clamp(math.floor(width * 0.36), 272, 380) else width
		local size = if wide then width - side - 14 else width
		local requested = props.exposure or data.exposure
		local stats = if type(props.stats) == "table" then props.stats else nil
		local resolution = if valid(data.width) and valid(data.height) then `{data.width} × {data.height}` else "—"
		local monitor = ui.column {
			width = size, shrink = false, gap = "normal",
			ui.row {
				align = "center", gap = "small",
				ui.icon { name = "monitor", tone = "muted" },
				ui.text { if type(props.source) == "string" then props.source else "Video monitor", truncate = true, weight = "semibold" },
				ui.spacer(),
				badge or ui.text { if supplied or video then "Supplied data" else "Unavailable", size = "small", tone = "muted" },
			},
			frame { width = size, video = video, preview = data.preview },
			telemetry(meter("Frame", number(data.frame, "%.0f")), meter("Resolution", resolution), meter("Samples", number(data.samples, "%.0f"))),
			props.controls and slider {
				label = "Exposure", width = math.min(size - 8, 360), min = 0.25, max = 2, step = 0.01,
				decimals = 2, unit = "×", default = 1, change = { instrument = "exposure" },
				value = if valid(requested) then math.clamp(requested, 0.25, 2) else 1,
			},
			telemetry(meter("Applied", number(data.exposure, "%.2f×")), meter("Mean luma", percent(data.luma)), meter("At ceiling", percent(data.clipped))),
			telemetry(meter("Source fps", number(data.fps, "%.1f")), meter("Target fps", number(data.rate, "%.0f")), meter("Missed", number(data.late, "%.0f"))),
			stats and telemetry(meter("Shown fps", number(stats.fps, "%.1f")), meter("Skipped", number(stats.skipped, "%.0f")), meter("Age", number(stats.latency, "%.1f ms"))),
		}
		local instruments = scopes {
			width = side, reading = data, controls = props.controls, parade = props.parade, linear = props.linear,
		}
		local layout: StackProps = { width = width, shrink = false, style = { gap = 14 }, monitor, instruments }
		return ui.column {
			grow = true, scroll = true, align = "center",
			if wide then ui.row(layout) else ui.column(layout),
		}
	end,
}
