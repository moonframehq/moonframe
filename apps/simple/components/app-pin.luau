-- The pin that keeps a window in the activity bar, over the window itself: a
-- list of issues found once is a click away from then on. The icon's own menu
-- there does the same (components/app-rail).

local icon_button = use "icon-button"

type Props = { mod: string, on: boolean? }

return component {
	title = "App Pin",
	category = "Simple",
	icon = "pin",
	description = "Keeps a chat's window, or an app, in the activity bar, or takes it off.",
	when = "Simple's shell only: it hears `{ keep = mod }` and `{ drop = mod }`.",
	props = {
		["mod"] = "the window's mod",
		["on"] = "it is kept there",
	},
	example = { mod = "window-1", on = true },

	build = function(props: Props)
		local on = props.on == true
		return icon_button {
			icon = if on then "pin-off" else "pin",
			size = "small",
			tooltip = if on then "Remove from the bar on the left" else "Pin to the bar on the left",
			active = on,
			msg = if on then { drop = props.mod } else { keep = props.mod },
		}
	end,
}
