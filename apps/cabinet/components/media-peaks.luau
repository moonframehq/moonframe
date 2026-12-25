-- Cabinet audio peaks: bars from the cached peaks the provider read. It
-- draws a still picture; there is no play button because nothing plays here.

return component {
	title = "Media Peaks",
	category = "Media",
	icon = "audio-waveform",
	description = "Static waveform from precomputed peaks (0..1) with an honest empty state.",
	when = "Previewing a selected sound file in Cabinet's media pane.",
	props = {
		peaks = "array of numbers 0..1, or nil while unknown",
		note = "optional message when no peaks are available",
		height = "default 72",
	},
	example = { peaks = { 0.1, 0.5, 0.9, 0.4, 0.2, 0.7, 0.3 } },
	build = function(props: any)
		local height = props.height or 72
		local peaks = props.peaks
		if not peaks or #peaks == 0 then
			return ui.column {
				height = height,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				ui.text { props.note or "Reading waveform…", size = "small", tone = "muted" },
			}
		end
		local bars: { any } = {}
		for _, value in peaks do
			local h = math.max(2, math.floor(math.clamp(value, 0, 1) * (height - 12)))
			table.insert(bars, ui.column {
				grow = true,
				justify = "center",
				align = "center",
				ui.column { height = h, width = 2, style = { radius = 1, background = "#7c5cff" } },
			})
		end
		return ui.row {
			height = height,
			gap = "none",
			padding = "small",
			surface = "muted",
			border = "all",
			style = { radius = 8 },
			table.unpack(bars),
		}
	end,
}
