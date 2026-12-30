-- Tells the provider that the page is on screen, and that it no longer is: the
-- numbers are read and kept up to date only between the two. The page itself
-- goes with it, so could not say so. Draws nothing.

type Props = { range: string }

return component {
	title = "Metrics Here",
	category = "Data",
	icon = "chart-column",
	description = "Asks for the metrics while it is on screen.",
	when = "Only in the Metrics plugin's page.",
	props = { ["range"] = "how far back the page looks as it opens" },
	example = { range = "7d" },
	init = function(_: any, props: Props)
		return {}, { { to = "provider:metrics", msg = { look = true, range = props.range } } }
	end,
	leave = function(): { any }
		return { { to = "provider:metrics", msg = { look = false } } }
	end,
	update = function(state: any): any
		return state
	end,
	build = function(): Element
		return ui.row { width = 0, height = 0, shrink = false }
	end,
}
