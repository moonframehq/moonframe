-- Cabinet video scrub: a poster or the bucketed frame the provider made, and
-- a strip under it where hovering or dragging asks for a frame. Nothing plays;
-- the arrow buttons are the keyboard route to the same request.

local icon_button = use "icon-button"

return component {
	title = "Media Scrub",
	category = "Media",
	icon = "film",
	description = "On-demand video frame scrub: one frame per request, never playback.",
	when = "Previewing a selected movie in Cabinet's media pane.",
	props = {
		frame = "optional absolute path of the current frame image",
		at = "scrub position 0..1",
		duration = "seconds, or nil while unknown",
		seconds = "optional time of the shown frame",
		note = "optional message when scrubbing is unavailable",
		height = "stage height, default 220",
	},
	example = { at = 0.4, duration = 90, seconds = 36 },
	build = function(props: any)
		local height = props.height or 220
		local at = math.clamp(props.at or 0, 0, 1)
		local ready = props.duration ~= nil and props.duration > 0

		local stage
		if props.frame then
			stage = ui.image { src = tostring(props.frame), fit = "contain", height = height - 8 }
		else
			stage = ui.column {
				gap = "small",
				align = "center",
				ui.icon { "film", size = "large", tone = "muted" },
				ui.text {
					props.note or (if ready then "Move over the strip to see a frame" else "Reading movie…"),
					size = "small",
					tone = "muted",
				},
			}
		end

		local cells: { any } = {}
		local active = math.min(math.floor(at * 24), 23)
		for i = 0, 23 do
			table.insert(cells, ui.column {
				grow = true,
				height = 18,
				style = { background = if i <= active then "#7c5cff/60" else "#7c5cff/12" },
			})
		end
		-- Hover alone asks for frames: the provider coalesces, newest wins.
		local strip = ui.row {
			height = 18,
			gap = "none",
			border = "all",
			style = { radius = 6 },
			pointer = { scrub = true },
			hover = true,
			table.unpack(cells),
		}

		local label = if props.seconds then string.format("%d:%02d", props.seconds // 60, props.seconds % 60) else "—"
		return ui.column {
			gap = "small",
			ui.column {
				height = height,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				stage,
			},
			if ready then strip else nil,
			if ready then ui.row {
				gap = "small",
				align = "center",
				icon_button { icon = "chevron-left", tooltip = "Previous frame", msg = { step = -1 } },
				ui.text { label, size = "small", tone = "muted", style = { font = "mono" } },
				icon_button { icon = "chevron-right", tooltip = "Next frame", msg = { step = 1 } },
			} else nil,
		}
	end,
}
