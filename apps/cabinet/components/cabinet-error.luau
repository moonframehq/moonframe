return component {
	title = "Cabinet File Error",
	category = "Feedback",
	icon = "triangle-alert",
	description = "A dismissible error from a file operation.",
	when = "The file provider reports an error.",
	props = { message = "file operation error" },
	example = { message = "The destination already exists." },
	build = function(props: { message: string })
		return ui.row {
			gap = "small",
			align = "center",
			border = "bottom",
			style = {
				padding = { 6, 14 },
				background = "danger/14",
			},
			ui.icon { "triangle-alert", size = "small", tone = "danger" },
			ui.text { props.message, size = "small", tone = "danger", truncate = true },
			ui.spacer(),
			ui.button {
				"Dismiss",
				small = true,
				variant = "ghost",
				msg = { clear_error = true },
				to = "provider:fs",
			},
		}
	end,
}
