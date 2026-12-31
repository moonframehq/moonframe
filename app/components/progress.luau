-- A thin rounded bar: filled smoothly to `value` (0 to 1), or, with `busy`,
-- a smooth sweeping bar for work of unknown size. A label and the percentage
-- can sit above it.

type Props = {
	value: number?,
	busy: boolean?,
	label: string?,
	detail: string?,
	tone: string?,
	width: number?,
	height: number?,
	percent: boolean?,
	class: string?,
	style: Style?,
}

local TONES = { accent = true, success = true, warning = true, danger = true, muted = true }

return component {
	title = "Progress",
	category = "Data",
	icon = "loader",
	description = "A thin rounded progress bar filled smoothly to a fraction, or a sweeping indeterminate bar, with an optional label and percentage.",
	when = "Progress of a task: a download, an index, a build step. Use `busy = true` when the size is unknown. For a reading such as memory use `meter`; for a quota with a reset use `usage-bar`; for a spinner alone use `ui.icon { name = \"loader-circle\", spin = true }`.",
	props = {
		["value"] = "0 to 1",
		["busy"] = "unknown size: a smooth sweeping indeterminate bar",
		["label"] = "text above the bar, left",
		["detail"] = "text above the bar, right (default the percentage)",
		["percent"] = "false hides the percentage",
		["tone"] = "accent (default) | success | warning | danger | muted",
		["width"] = "bar width in pixels (default 240)",
		["height"] = "bar thickness in pixels (default 4)",
		["class"] = "extra class for the bar (`background` is the track, `color` or `gradient` the fill)",
		["style"] = "inline style for the bar",
	},
	styles = {
		[".progress"] = { gap = 6 },
		[".progress-label"] = { size = "small", color = "foreground", weight = "medium" },
		[".progress-detail"] = { size = "small", color = "muted-foreground" },
		[".progress-bar"] = { background = "muted-foreground/20", radius = 999 },
	},
	example = { label = "Indexing workspace", value = 0.64, detail = "1,284 of 2,006 files", width = 280 },

	build = function(props: Props)
		local width = props.width or 240
		local height = props.height or 4
		local tone = if props.tone and TONES[props.tone] then props.tone else "accent"
		local bar_class: any = if props.class then { "progress-bar", props.class } else "progress-bar"

		local bar = if props.busy
			then ui.progress {
				class = bar_class,
				style = props.style,
				busy = true,
				tone = tone :: any,
				width = width,
				height = height,
			}
			else ui.progress {
				class = bar_class,
				style = props.style,
				value = math.clamp(props.value or 0, 0, 1),
				tone = tone :: any,
				width = width,
				height = height,
			}

		local detail = props.detail
		if detail == nil and not props.busy and props.percent ~= false then
			detail = `{math.floor(math.clamp(props.value or 0, 0, 1) * 100 + 0.5)}%`
		end
		local header = if props.label or detail
			then ui.row {
				align = "center",
				gap = "small",
				width = width,
				props.label and ui.text { props.label, class = "progress-label", truncate = true },
				ui.spacer(),
				detail and ui.text { detail, class = "progress-detail" },
			}
			else nil
		return ui.column { class = "progress", header, bar }
	end,
}
