-- The same launch choices on Home and in Saved UIs.
local dropdown = use "dropdown"

type Props = { start: string, saved: { any }?, open: boolean?, width: number? }

return component {
	title = "Start Picker",
	category = "Simple",
	icon = "house",
	description = "What Simple opens with, including any UI the user saved.",
	when = "Home and Saved UIs hear choose, close and { starts = id }.",
	props = {
		["start"] = "last, new, home or the id of a saved UI",
		["saved"] = "the saved UIs, each with an id and name",
		["open"] = "the menu is open",
		["width"] = "the width of the button in pixels",
	},
	example = { start = "home" },

	build = function(props: Props)
		local options: { any } = {
			{ id = "last", label = "Where I left off", icon = "history" },
			{ id = "new", label = "A new chat", icon = "square-pen" },
			{ id = "home", label = "Home", icon = "house" },
		}
		if props.saved and #props.saved > 0 then
			table.insert(options, "separator")
			table.insert(options, { heading = "Custom home" })
			for _, saved in props.saved do
				table.insert(options, { id = saved.id, label = saved.name, icon = "bookmark" })
			end
		end
		return dropdown {
			open = props.open,
			selected = props.start,
			placeholder = "Home",
			options = options,
			toggle = "choose",
			dismiss = "close",
			event = "starts",
			trigger_width = props.width,
			width = 230,
			max_height = 280,
		}
	end,
}
