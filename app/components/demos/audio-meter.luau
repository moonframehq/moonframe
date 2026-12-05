-- Vertical meter bridge and horizontal stereo transport meter with dB scale.
local audio_meter = use "audio-meter"

return mod {
	view = function()
		return ui.row {
			gap = "large",
			align = "end",
			ui.column {
				gap = "small",
				align = "center",
				audio_meter {
					height = 140,
					scale = true,
					channels = {
						{ name = "L", level = -18, peak = -9 },
						{ name = "R", level = -4, peak = -1 },
					},
				},
				ui.text { "Vertical meter bridge", size = "small", tone = "muted" },
			},
			ui.column {
				gap = "small",
				audio_meter {
					orientation = "horizontal",
					width = 180,
					bar = 6,
					scale = true,
					tooltip = "Level while recording and playing",
					channels = {
						{ name = "L", level = -14, peak = -6 },
						{ name = "R", level = -2, peak = -0.5 },
					},
				},
				ui.text { "Horizontal stereo with dB scale", size = "small", tone = "muted" },
			},
		}
	end,
}
