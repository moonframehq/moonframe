-- The chats Simple ships to try, as pictures of their windows: what a new
-- user sees before they have an idea of their own.

local example_card = use "example-card"
local icon_button = use "icon-button"
local switch = use "switch"

type Props = { examples: { any }, back: boolean?, hidden: boolean? }

return component {
	title = "Example Gallery",
	category = "Simple",
	icon = "sparkles",
	description = "The example chats an app ships, as cards with a picture of each window; those not opened yet have a dot.",
	when = "Simple's Apps page, on Examples.",
	props = {
		["hidden"] = "the welcome cards are hidden in new chats",
		["back"] = "a button back to the page it is a place of: it sends `back`",
		["examples"] = "`app.chat.examples.list`. A click sends { example = id }, the buttons \"read-examples\" and { hide_examples = boolean }",
	},
	styles = {
		[".example-gallery"] = { padding = { 12, 20, 20, 20 }, gap = 14 },
		[".example-cards"] = { gap = 10 },
	},
	example = {
		examples = {
			{
				id = "verbs",
				title = "Practice Spanish verbs",
				unread = true,
				picture = {
					width = 206,
					height = 104,
					marks = "0,0,206,104,secondary/60;28,62,46,16,success/50;80,62,46,16,muted-foreground/20;132,62,46,16,muted-foreground/20",
					words = { { x = 0, y = 28, width = 206, text = "fuimos", center = true, large = true } },
				},
			},
		},
	},

	build = function(props: Props)
		local cards: { any } = {}
		local unread = false
		for _, example in props.examples do
			table.insert(cards, example_card { example = example })
			unread = unread or example.unread == true
		end
		return ui.column {
			class = "example-gallery",
			grow = true,
			scroll = true,
			ui.row {
				shrink = false,
				align = "center",
				gap = "small",
				props.back and icon_button { icon = "arrow-left", tooltip = "Back to Apps", msg = "back" },
				ui.column {
					grow = true,
					gap = "none",
					ui.text { "Examples", size = "large", weight = "semibold" },
					ui.text { "Open one and try it. Nothing here uses your agent until you ask.", size = "small", tone = "muted", wrap = true },
				},
				unread and icon_button { icon = "check-check", size = "small", tooltip = "Mark all as read", msg = "read-examples" },
				#props.examples > 0 and ui.row {
					shrink = false,
					switch {
						small = true, label = "Show in new chats", on = not props.hidden,
						msg = { hide_examples = not props.hidden },
					},
				},
			},
			ui.row { class = "example-cards", wrap = true, table.unpack(cards) },
		}
	end,
}
