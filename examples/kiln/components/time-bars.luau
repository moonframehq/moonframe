-- Bars over time on a scale: a bar per step, dashed gridlines behind, and a
-- time under each whole minute (or five). Placed in pixels, so a hundred
-- bars stay a hundred boxes.

type Props = {
	start: number,
	step: number,
	values: { number },
	width: number,
	height: number?,
	every: number,
	label: (number) -> string,
}

local AXIS = 40
-- Tops of the scale that split into three round steps.
local TOPS = { 60, 150, 300, 600, 900, 1500, 3000, 6000 }

return component {
	title = "Time Bars",
	category = "Data",
	icon = "chart-column",
	description = "Counts per step of time as thin bars, with a scale, dashed gridlines and times underneath.",
	when = "A hundred or so counts over the last minutes. For a few labelled or stacked buckets use `bar-chart`; for a tiny trend `sparkline`.",
	props = {
		["start"] = "the first bar's time, seconds since 1970",
		["step"] = "seconds a bar covers",
		["values"] = "a count per bar, oldest first; the last, still running, is paler",
		["width"] = "pixels, the scale included",
		["height"] = "the plot's height in pixels (default 108)",
		["every"] = "seconds between two times underneath",
		["label"] = "writes a time",
	},
	styles = {
		[".time-bars-bar"] = { background = "accent", radius = { 1.5, 1.5, 0, 0 } },
		[".time-bars-last"] = { opacity = 0.6 },
		[".time-bars-grid"] = { color = "muted-foreground/22" },
		[".time-bars-label"] = { size = 11, color = "muted-foreground" },
	},
	example = {
		start = 0,
		step = 3,
		values = { 160, 180, 220, 260, 240, 300, 340, 320, 380, 410, 390, 120 },
		width = 360,
		every = 12,
		label = function(at)
			return `{at}s`
		end,
	},

	build = function(props: Props)
		local height = props.height or 108
		local values = props.values
		local plot = props.width - AXIS
		local slot = plot / #values
		local bar = math.max(1, math.floor((slot - math.max(1, slot * 0.28)) * 2 + 0.5) / 2)
		local most = math.max(table.unpack(values))
		local top = TOPS[#TOPS]
		for _, known in TOPS do
			if known >= most then
				top = known
				break
			end
		end

		local parts: { Element } = {}
		for step = 0, 3 do
			local y = height * (1 - step / 3)
			table.insert(parts, ui.row {
				-- A line keeps 4 pixels around its plot.
				float = { top = y - 5, left = AXIS - 4 },
				width = plot + 8,
				height = 10,
				ui.line { points = { 0, 0 }, dashed = true, stroke = 1, width = plot + 8, height = 10, class = "time-bars-grid" },
			})
			table.insert(parts, ui.row {
				float = { top = y - 8, left = 0 },
				width = AXIS - 14,
				height = 16,
				align = "center",
				justify = "end",
				ui.text { tostring(top * step // 3), class = "time-bars-label", wrap = false },
			})
		end
		for index, value in values do
			local at = props.start + (index - 1) * props.step
			local left = AXIS + (index - 1) * slot
			local tall = math.max(1, value / top * height)
			table.insert(parts, ui.row {
				class = if index == #values then { "time-bars-bar", "time-bars-last" } else "time-bars-bar",
				float = { top = height - tall, left = left },
				width = bar,
				height = tall,
			})
			if at % props.every < props.step and left > AXIS + 24 and left < props.width - 24 then
				table.insert(parts, ui.row {
					float = { top = height + 9, left = left - 40 },
					width = 80,
					justify = "center",
					ui.text { props.label(at - at % props.every), class = "time-bars-label", wrap = false },
				})
			end
		end
		return ui.column { gap = "none", width = props.width, height = height + 28, shrink = false, table.unpack(parts) }
	end,
}
