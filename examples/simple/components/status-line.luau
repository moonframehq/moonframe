-- The line under the chat, for what packages say there.

type Props = { height: number }

return component {
	title = "Status Line",
	category = "Simple",
	icon = "panel-bottom",
	description = "The mods packages add to the regions `status` and `status-right`, in a line.",
	when = "Simple's shell only.",
	props = {
		["height"] = "how high it is",
	},
	example = { height = 28 },

	build = function(props: Props)
		return ui.row {
			class = "simple-status",
			-- Set, so the regions hide the mods that don't fit.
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
