-- What a window that went back to an earlier version says, over its corner, or
-- one that was repaired by itself.

local icon_button = use "icon-button"

type Props = { title: string, replaced: string, mended: boolean? }

return component {
	title = "Went Back",
	category = "Simple",
	icon = "undo-2",
	description = "Says which version a chat's window went back to, or that it was repaired, with Undo.",
	when = "Simple's shell only: it hears `{ undo = version }`, and `{ went_back = false }` to put it away.",
	props = {
		["title"] = "the version it went back to",
		["replaced"] = "the version it was before",
		["mended"] = "it broke and was repaired, rather than gone back",
	},
	styles = {
		[".went-back"] = {
			background = "card",
			border = "all",
			border_color = "border",
			radius = 999,
			padding = { 4, 6, 4, 14 },
			gap = 6,
			shadow = "0 4px 16px #0000001f",
		},
	},
	example = { title = "Training plan", replaced = "1" },

	build = function(props: Props)
		return ui.row {
			class = "went-back",
			float = { bottom = 14, left = 14 },
			hug = true,
			align = "center",
			ui.row { max_width = 280, ui.text { if props.mended then "Fixed a problem in this window" else `Back to “{props.title}”`, size = "small", truncate = true } },
			ui.button { "Undo", small = true, variant = "ghost", msg = { undo = props.replaced } },
			icon_button { icon = "close", size = "small", tooltip = "Dismiss", msg = { went_back = false } },
		}
	end,
}
