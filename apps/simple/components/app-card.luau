-- An app on Simple's Apps page: a picture of its window over its name.

local example_picture = use "example-picture"
local ui_sketch = use "ui-sketch"

type Props = {
	id: string,
	title: string,
	note: string?,
	width: number,
	picture: any?,
	sketch: any?,
	icon: string?,
	unread: boolean?,
	selected: boolean?,
	msg: any,
}

local function height_of(width: number): number
	return math.floor(width * 0.42)
end

return component {
	title = "App Card",
	category = "Simple",
	icon = "panels-top-left",
	description = "An app as a picture of its window over its name.",
	when = "Simple's Apps page only.",
	props = {
		["id"] = "the app's",
		["title"] = "its name",
		["note"] = "a line under the name",
		["width"] = "pixels",
		["picture"] = "an example's `picture`",
		["sketch"] = "or a saved UI's `sketch`",
		["icon"] = "or, with neither, the icon of its window",
		["unread"] = "not opened yet: a dot by the name",
		["selected"] = "the one picked",
		["msg"] = "sent by a click",
	},
	styles = {
		[".app-card"] = { background = "card", border = "all", border_color = "border", radius = 10, clip = true },
		[".app-card:hover"] = { border_color = "muted-foreground/60" },
		[".app-card:selected"] = { border_color = "accent" },
		[".app-card-name"] = { padding = { 8, 10 }, gap = 7 },
		[".app-card-unread"] = { background = "accent", radius = 4 },
		[".app-card-window"] = { background = "secondary/60", radius = 9 },
	},
	example = { id = "trip", title = "Three days in Lisbon", width = 200, icon = "map" },

	build = function(props: Props)
		local height = height_of(props.width)
		local picture: any = props.picture and table.clone(props.picture)
		if picture then
			picture.width = math.min(picture.width, props.width - 2)
		end
		return ui.column {
			key = `app-card-{(string.gsub(props.id, "[^%w_-]", "-"))}`,
			class = "app-card",
			width = props.width,
			shrink = false,
			gap = "none",
			selected = props.selected == true,
			msg = props.msg,
			accessibility_label = if props.unread then `{props.title}, not opened yet` else props.title,
			ui.row {
				class = "app-card-window",
				height = height,
				shrink = false,
				style = { clip = true },
				if picture
					then example_picture { picture = picture }
					else ui_sketch { sketch = props.sketch, width = props.width - 2, height = height, icon = props.icon, state = "bare" },
			},
			ui.row {
				class = "app-card-name",
				align = "center",
				props.unread and ui.row { class = "app-card-unread", width = 8, height = 8, shrink = false },
				ui.column {
					grow = true,
					gap = "none",
					ui.text { props.title, size = "small", weight = if props.unread or props.selected then "semibold" else nil, truncate = true },
					props.note and ui.text { props.note, size = "small", tone = "muted", truncate = true },
				},
			},
		}
	end,
}
