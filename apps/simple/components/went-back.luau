-- What a window that went back to an earlier version says, over its corner, or
-- one that broke: that it is being repaired, was, or could not be.

local icon_button = use "icon-button"
local loading = use "loading"

type Props = { title: string?, replaced: string?, mended: boolean?, mending: string? }

local MENDING: { [string]: string } = {
	fixing = "Something broke here. Fixing it…",
	testing = "Testing the fix…",
	failed = "This could not be fixed automatically",
}

return component {
	title = "Went Back",
	category = "Simple",
	icon = "undo-2",
	description = "Says which version a chat's window went back to, or that it was repaired, with Undo; before that, how the repair goes.",
	when = "Simple's shell only: it hears `{ undo = version }`, and `{ went_back = false }` to put it away. `window-mender` draws it with `mending`, and hears `{ mend_stop = true }`.",
	props = {
		["title"] = "the version it went back to",
		["replaced"] = "the version it was before",
		["mended"] = "it broke and was repaired, rather than gone back",
		["mending"] = "`fixing`, `testing` or `failed`, of a repair under way or given up",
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
		-- As tall as with a button, and even at both ends.
		[".mend-testing"] = { padding = { 9, 14 } },
	},
	example = { title = "Training plan", replaced = "1" },

	build = function(props: Props)
		if props.mending then
			local failed = props.mending == "failed"
			return ui.row {
				class = if props.mending == "testing" then "went-back mend-testing" else "went-back",
				float = { bottom = 14, left = 14 },
				hug = true,
				align = "center",
				if failed then ui.text { MENDING.failed, size = "small" } else loading { text = MENDING[props.mending] },
				failed and icon_button { icon = "close", size = "small", tooltip = "Dismiss", msg = { mend_stop = true } },
				-- Not once it is tested: it may be written by then.
				props.mending == "fixing" and ui.button { "Stop", small = true, variant = "ghost", msg = { mend_stop = true } },
			}
		end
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
