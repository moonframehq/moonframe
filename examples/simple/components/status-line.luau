-- The line under the chat that packages add to.

type Props = { height: number }

return component {
	title = "Status Line",
	category = "Simple",
	icon = "panel-bottom",
	description = "What packages say under the chat, on the left and on the right.",
	when = "Simple's shell only.",
	props = {
		["height"] = "set, so the regions hide the mods that don't fit",
	},
	example = { height = 28 },

	build = function(props: Props)
		return ui.row {
			class = "simple-status",
			height = props.height,
			shrink = false,
			align = "center",
			justify = "between",
			gap = "large",
			ui.region { name = "status", direction = "row", gap = "large" },
			ui.region { name = "status-right", direction = "row", gap = "large", justify = "end" },
		}
	end,
}
