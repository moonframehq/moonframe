-- Sound levels as a meter bridge or transport bar draws them: one bar per
-- channel in decibels, vertical or horizontal, with multi-zone green/amber/red
-- segments, a held peak marker, and an optional dB scale.

type Channel = {
	level: number,
	peak: number?,
	name: string?,
}

type Props = {
	channels: { Channel },
	orientation: ("vertical" | "horizontal")?,
	width: number?,
	height: number?,
	bar: number?,
	floor: number?,
	warn: number?,
	danger: number?,
	scale: boolean?,
	marks: { number }?,
	tooltip: string?,
}

local DEFAULT_MARKS: { number } = { -48, -36, -24, -12, 0 }

return component {
	title = "Audio Meter",
	category = "Data",
	icon = "mic",
	description = "Vertical or horizontal sound level bars per channel in dBFS, with green/amber/red zones, a held peak marker, and an optional dB scale.",
	when = "Sound levels while recording or playing, from values an engine or `app.audio` published. Use `orientation = \"horizontal\"` with `scale = true` inside a `transport-bar`; use the default vertical orientation for a mixer meter bridge. For a fraction that isn't sound use `vertical-bar` or `meter`.",
	props = {
		["channels"] = "list of { level, peak?, name? }, levels in dBFS (0 is full scale)",
		["orientation"] = "\"vertical\" (default, meter bridge) or \"horizontal\" (stacked L/R bars for a transport bar)",
		["width"] = "bar length in pixels when horizontal (default 140)",
		["height"] = "bar length in pixels when vertical (default 140)",
		["bar"] = "each bar's thickness in pixels (default 10 vertical, 5 horizontal)",
		["floor"] = "the level at the quiet end, in dBFS (default -60)",
		["warn"] = "the level where the amber zone starts, in dBFS (default -12)",
		["danger"] = "the level where the danger zone starts, in dBFS (default -3)",
		["scale"] = "show dB tick labels along the meter (default false)",
		["marks"] = "dB values labelled when `scale` is true (default { -48, -36, -24, -12, 0 })",
		["tooltip"] = "hover tooltip text (e.g. \"Level while recording and playing\")",
	},
	styles = {
		[".audio-meter-track"] = { background = "muted-foreground/20", radius = 2, clip = true },
		[".audio-meter-fill"] = { background = "success" },
		[".audio-meter-warn"] = { background = "warning" },
		[".audio-meter-danger"] = { background = "danger" },
		[".audio-meter-peak"] = { background = "foreground" },
		[".audio-meter-label"] = { size = "small", color = "muted-foreground" },
		[".audio-meter-mark"] = { font = "mono", font_size = 9, color = "muted-foreground" },
	},
	example = {
		orientation = "horizontal",
		width = 160,
		scale = true,
		tooltip = "Level while recording and playing",
		channels = {
			{ name = "L", level = -14, peak = -6 },
			{ name = "R", level = -8, peak = -2 },
		},
	},

	build = function(props: Props)
		local horizontal = props.orientation == "horizontal"
		local floor = props.floor or -60
		local warn = props.warn or -12
		local danger = props.danger or -3
		local span = math.max(1, -floor)
		local function fraction(level: number): number
			return math.clamp((level - floor) / span, 0, 1)
		end

		local warn_frac = fraction(warn)
		local danger_frac = fraction(danger)

		if horizontal then
			local width = props.width or 140
			local bar = props.bar or 5
			local tracks: { Element } = {}
			for index, channel in props.channels do
				local lvl = fraction(channel.level)
				local green_f = math.min(lvl, warn_frac)
				local warn_f = math.max(0, math.min(lvl, danger_frac) - warn_frac)
				local danger_f = math.max(0, lvl - danger_frac)

				local segments: { Element } = {}
				if green_f > 0 then
					table.insert(segments, ui.row {
						class = "audio-meter-fill",
						float = { left = 0, top = 0 },
						width = green_f * width,
						height = bar,
					})
				end
				if warn_f > 0 then
					table.insert(segments, ui.row {
						class = { "audio-meter-fill", "audio-meter-warn" },
						float = { left = warn_frac * width, top = 0 },
						width = warn_f * width,
						height = bar,
					})
				end
				if danger_f > 0 then
					table.insert(segments, ui.row {
						class = { "audio-meter-fill", "audio-meter-danger" },
						float = { left = danger_frac * width, top = 0 },
						width = danger_f * width,
						height = bar,
					})
				end
				if channel.peak and channel.peak > floor + 0.5 then
					table.insert(segments, ui.row {
						class = "audio-meter-peak",
						float = { left = math.clamp(fraction(channel.peak) * (width - 2), 0, width - 2), top = 0 },
						width = 2,
						height = bar,
					})
				end

				tracks[index] = ui.row {
					class = "audio-meter-track",
					width = width,
					height = bar,
					table.unpack(segments),
				}
			end

			local scale_row: Element? = nil
			if props.scale then
				local marks = props.marks or DEFAULT_MARKS
				local labels: { Element } = {}
				for idx, mark in marks do
					local text = tostring(mark)
					local est_w = #text * 5.5
					local frac = fraction(mark)
					-- Position each mark at its true dB fraction along the bar,
					-- clamped so edge marks stay flush inside the meter width.
					local left = math.clamp(frac * width - est_w * 0.5, 0, math.max(0, width - est_w))
					labels[idx] = ui.row {
						float = { left = left, top = 0 },
						ui.text { text, class = "audio-meter-mark", wrap = false },
					}
				end
				scale_row = ui.row {
					width = width,
					height = 12,
					table.unpack(labels),
				}
			end

			return ui.column {
				hug = true,
				shrink = false,
				style = { gap = 3 },
				tooltip = props.tooltip,
				ui.column {
					hug = true,
					style = { gap = 3 },
					table.unpack(tracks),
				},
				scale_row,
			}
		end

		local height = props.height or 140
		local bar = props.bar or 10
		local bars: { Element } = {}
		for index, channel in props.channels do
			local lvl = fraction(channel.level)
			local green_f = math.min(lvl, warn_frac)
			local warn_f = math.max(0, math.min(lvl, danger_frac) - warn_frac)
			local danger_f = math.max(0, lvl - danger_frac)

			local segments: { Element } = {}
			if green_f > 0 then
				table.insert(segments, ui.row {
					class = "audio-meter-fill",
					float = { left = 0, bottom = 0 },
					width = bar,
					height = green_f * height,
				})
			end
			if warn_f > 0 then
				table.insert(segments, ui.row {
					class = { "audio-meter-fill", "audio-meter-warn" },
					float = { left = 0, bottom = warn_frac * height },
					width = bar,
					height = warn_f * height,
				})
			end
			if danger_f > 0 then
				table.insert(segments, ui.row {
					class = { "audio-meter-fill", "audio-meter-danger" },
					float = { left = 0, bottom = danger_frac * height },
					width = bar,
					height = danger_f * height,
				})
			end
			if channel.peak and channel.peak > floor + 0.5 then
				table.insert(segments, ui.row {
					class = "audio-meter-peak",
					float = { left = 0, bottom = math.clamp(fraction(channel.peak) * (height - 2), 0, height - 2) },
					width = bar,
					height = 2,
				})
			end

			bars[index] = ui.column {
				align = "center",
				gap = "small",
				hug = true,
				ui.row {
					class = "audio-meter-track",
					width = bar,
					height = height,
					table.unpack(segments),
				},
				channel.name and ui.text { channel.name, class = "audio-meter-label" },
			}
		end

		local scale_col: Element? = nil
		if props.scale then
			local marks = props.marks or DEFAULT_MARKS
			local labels: { Element } = {}
			local label_h = 11
			for idx, mark in marks do
				local frac = fraction(mark)
				local bottom = math.clamp(frac * height - label_h * 0.5, 0, math.max(0, height - label_h))
				labels[idx] = ui.row {
					float = { right = 0, bottom = bottom },
					ui.text { tostring(mark), class = "audio-meter-mark", wrap = false },
				}
			end
			scale_col = ui.column {
				width = 24,
				height = height,
				shrink = false,
				table.unpack(labels),
			}
		end

		return ui.row {
			gap = "small",
			hug = true,
			tooltip = props.tooltip,
			scale_col,
			table.unpack(bars),
		}
	end,
}
