-- The name, the tile and its symbols of an app to install or export. The
-- sheet that draws it keeps what is picked.

local swatches = use "swatches"

type Props = {
	name: string,
	icon: any,
	color: string,
	picture: string?,
	pictured: boolean?,
	symbols: boolean?,
	submit: string?,
	problem: string?,
}

local COLORS = { "#2563eb", "#7c3aed", "#db2777", "#ea580c", "#16a34a", "#0d9488", "#475569" }
local SYMBOLS: { any } = {
	"app-window", "house", "star", "heart", "activity", "chart-column", "chart-line", "calendar",
	"clock", "list-checks", "notebook", "book-open", "map", "plane", "music", "camera",
	"image", "video", "wallet", "shopping-cart", "utensils", "dumbbell", "leaf", "flask-conical",
	"rocket", "code", "terminal", "database", "mail", "users", "gamepad-2", "lightbulb",
}
local ICON = 76

return component {
	title = "App Face",
	category = "Simple",
	icon = "app-window",
	description = "An app's name and icon, to change: a symbol on a colored tile, or a picture.",
	when = "Simple's `install-app` and `export-app` only. They hear `{ msg = \"name\", value }`, `symbols`, `{ symbol }`, `{ color }` and `picture`, `dismiss` and `submit`.",
	props = {
		["name"] = "the app's name",
		["icon"] = "the symbol",
		["color"] = "the tile's color",
		["picture"] = "the file of a picture picked instead",
		["pictured"] = "it has a picture, which is not here any more",
		["symbols"] = "show the symbols",
		["submit"] = "msg of Enter in the name",
		["problem"] = "what is wrong with the name",
	},
	styles = {
		[".install-app-name"] = { background = "background", border = "all", border_color = "border", radius = 7, padding = { 6, 10 } },
		[".install-app-icon:hover"] = { opacity = 0.85 },
		[".install-app-symbol"] = { radius = 7 },
		[".install-app-symbol:hover"] = { background = "list-hover" },
		[".install-app-symbol:selected"] = { background = "secondary" },
	},
	example = { name = "Race training", icon = "activity", color = COLORS[1] },

	build = function(props: Props)
		local plain = not props.picture and not props.pictured
		local shown: any = if props.pictured then "image" else props.icon
		local tile = ui.row {
			class = "install-app-icon",
			width = ICON,
			height = ICON,
			shrink = false,
			align = "center",
			justify = "center",
			tooltip = "Change the icon",
			accessibility_label = "Change the icon",
			msg = "symbols",
			style = { background = if props.picture then nil else props.color, radius = 17, color = "#ffffff" },
			if props.picture
				then ui.image { src = props.picture, width = ICON, height = ICON, fit = "cover", style = { radius = 17 } }
				else ui.icon { name = shown, style = { color = "#ffffff", size = 41 } },
		}
		local cells: { any } = {}
		for _, symbol in if props.symbols then SYMBOLS else {} :: { any } do
			table.insert(cells, ui.row {
				class = "install-app-symbol",
				width = 36,
				height = 34,
				align = "center",
				justify = "center",
				selected = props.icon == symbol and plain,
				accessibility_label = symbol,
				msg = { symbol = symbol },
				ui.icon { name = symbol },
			})
		end
		return ui.column {
			style = { gap = 10 },
			ui.row {
				align = "center",
				style = { gap = 16 },
				tile,
				ui.column {
					grow = true,
					style = { gap = 10 },
					ui.input { id = "name", class = "install-app-name", grow = true, focus = true, value = props.name, placeholder = "Name", change = "name", submit = props.submit, keys = { escape = "dismiss" } },
					props.problem and ui.text { props.problem, size = "small", tone = "danger", wrap = true },
					swatches { colors = COLORS, selected = if plain then props.color else nil, event = "color", size = 20 },
				},
			},
			props.symbols and ui.column {
				gap = "small",
				ui.row { gap = "none", wrap = true, table.unpack(cells) },
				ui.button { "Use a Picture…", icon = "image", small = true, variant = "ghost", msg = "picture" },
			},
			props.pictured and ui.text { "Pick its icon again to change it.", size = "small", tone = "muted" },
		}
	end,
}
