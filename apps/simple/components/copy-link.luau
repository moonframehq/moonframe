-- "Copy link": puts a `simple://` link to an app of the activity bar on the
-- clipboard; components/simple-links opens it. A saved UI's card menu copies
-- one too (components/saved-uis).

type Props = {
	kind: "app" | "saved",
	-- The app's or saved UI's id.
	target: string,
}

return component {
	title = "Copy Link",
	category = "Simple",
	icon = "link",
	description = "A button that copies a simple:// link to an app or a saved UI.",
	when = "Simple's app bar.",
	props = {
		["kind"] = "`app` or `saved`",
		["target"] = "the app's or saved UI's id",
	},
	example = { kind = "app", target = "schedules" },

	build = function(props: Props)
		return ui.button {
			icon = "link",
			small = true,
			variant = "ghost",
			tooltip = "Copy link",
			accessibility_label = "Copy a link to this app",
			copy = `simple://{props.kind}/{props.target}`,
		}
	end,
}
