-- One example as a card: the picture of its window over its title.

local example_picture = use "example-picture"

type Props = { example: any }

return component {
	title = "Example Card",
	category = "Simple",
	icon = "sparkles",
	description = "An example chat as a picture of its window over its title; one not opened yet has a dot.",
	when = "`example-gallery` and `simple-welcome` draw it.",
	props = {
		["example"] = "one of `app.chat.examples.list`. A click sends { example = id }",
	},
	styles = {
		[".example-card"] = { background = "card", border = "all", border_color = "border", radius = 10, clip = true },
		[".example-card:hover"] = { border_color = "muted-foreground/60" },
		[".example-name"] = { padding = { 9, 10 }, gap = 7 },
		[".example-unread"] = { background = "accent", radius = 4 },
	},
	example = {
		example = {
			id = "factory",
			title = "Run a factory of agents",
			unread = true,
			picture = { width = 206, height = 104, marks = "0,0,206,104,secondary/60;13,29,54,62,card;76,29,54,62,card;139,29,54,62,card" },
		},
	},

	build = function(props: Props)
		local example = props.example
		return ui.column {
			key = `example-{example.id}`,
			class = "example-card",
			-- As wide as its picture, and the line around it.
			width = (example.picture and example.picture.width or 206) + 2,
			shrink = false,
			gap = "none",
			msg = { example = example.id },
			accessibility_label = if example.unread then `{example.title}, not opened yet` else example.title,
			example.picture and example_picture { picture = example.picture },
			ui.row {
				class = "example-name",
				shrink = false,
				align = "center",
				example.unread and ui.row { class = "example-unread", width = 8, height = 8, shrink = false },
				ui.text { example.title, size = "small", weight = if example.unread then "semibold" else nil, truncate = true },
			},
		}
	end,
}
