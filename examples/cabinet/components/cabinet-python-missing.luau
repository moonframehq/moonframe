-- What a Python-backed view (Search Folder, Recent Changes, Media Preview,
-- Developer) shows once its process provider has ended instead of a loading
-- line that never finishes. Cabinet ships these providers as optional: the
-- app runs without Python 3, and each such view says so here.
return component {
	title = "Cabinet Python Missing",
	category = "Feedback",
	icon = "triangle-alert",
	description = "Says a Python-backed view cannot run and why.",
	when = "A view's process provider has stopped, failed to start or is restarting after it ended.",
	props = {
		feature = "the view's name",
		reason = "what the provider said when it ended",
	},
	example = { feature = "Search Folder", reason = "python3: No such file or directory" },
	build = function(props: { feature: string, reason: string? })
		return ui.column {
			grow = true,
			justify = "center",
			align = "center",
			padding = "large",
			gap = "small",
			ui.icon { "triangle-alert", size = "large", tone = "warning" },
			ui.text { props.feature .. " needs Python 3", weight = "semibold" },
			ui.text {
				"Install Python 3 (on macOS, run xcode-select --install), then reopen Cabinet.",
				size = "small",
				tone = "muted",
				wrap = true,
			},
			if props.reason and props.reason ~= ""
				then ui.text { props.reason, size = "small", tone = "muted", wrap = true }
				else nil,
		}
	end,
}
